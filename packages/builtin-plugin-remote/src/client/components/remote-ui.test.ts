// @vitest-environment jsdom
import type { RemoteKey } from '../locales/index'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { zh } from '../locales/index'

const mocks = vi.hoisted(() => ({
  getSettings: vi.fn(),
  postSettings: vi.fn(),
  getMachines: vi.fn(),
  postMachines: vi.fn(),
  deleteMachines: vi.fn(),
  postMachinesConnect: vi.fn(),
  postMachinesDisconnect: vi.fn(),
  postMachinesTest: vi.fn(),
  postMachinesInstall: vi.fn(),
  getCoreInstance: vi.fn(),
  getSyncPreview: vi.fn(),
  postSyncApply: vi.fn(),
}))

vi.mock('@deepseek-ai/dsh-client-ui-primitives', () => ({
  Button: ({ children, onClick, disabled, ...rest }: Record<string, unknown>) =>
    createElement('button', { type: 'button', onClick, disabled, ...rest }, children as never),
  Input: (props: Record<string, unknown>) => createElement('input', props),
  Switch: ({ checked, onChange, label, disabled }: { checked?: boolean, onChange?: (next: boolean) => void, label?: string, disabled?: boolean }) =>
    createElement('input', {
      'type': 'checkbox',
      'role': 'switch',
      'aria-label': label,
      'checked': checked === true,
      disabled,
      'onChange': (event: { target: { checked: boolean } }) => onChange?.(event.target.checked),
    }),
  Tag: ({ children, ...rest }: Record<string, unknown>) => createElement('span', rest, children as never),
  StateDot: ({ state }: { state?: string }) => createElement('span', { 'data-state': state }),
  Toast: ({ text }: { text?: string }) => createElement('div', { role: 'status' }, text),
  Menu: ({ open, anchor, items, onSelect }: { open?: boolean, anchor?: unknown, items?: Array<{ id: string, label: string, disabled?: boolean }>, onSelect?: (id: string) => void }) =>
    createElement(
      'div',
      null,
      anchor as never,
      open
        ? createElement(
            'div',
            { role: 'menu' },
            ...(items ?? []).map(item =>
              createElement('button', { key: item.id, type: 'button', role: 'menuitem', disabled: item.disabled, onClick: () => onSelect?.(item.id) }, item.label),
            ),
          )
        : null,
    ),
  Modal: ({ open, title, description, children, footer }: { open?: boolean, title?: string, description?: string, children?: unknown, footer?: unknown }) =>
    open
      ? createElement(
          'div',
          { 'role': 'dialog', 'aria-label': title },
          title ? createElement('h3', null, title) : null,
          description ? createElement('p', null, description) : null,
          children as never,
          footer ? createElement('div', null, footer as never) : null,
        )
      : null,
}))

vi.mock('../apis/index', () => ({
  getSettings: mocks.getSettings,
  postSettings: mocks.postSettings,
  getMachines: mocks.getMachines,
  postMachines: mocks.postMachines,
  deleteMachines: mocks.deleteMachines,
  postMachinesConnect: mocks.postMachinesConnect,
  postMachinesDisconnect: mocks.postMachinesDisconnect,
  postMachinesTest: mocks.postMachinesTest,
  postMachinesInstall: mocks.postMachinesInstall,
  getCoreInstance: mocks.getCoreInstance,
  getSyncPreview: mocks.getSyncPreview,
  postSyncApply: mocks.postSyncApply,
  getSessionRole: async () => ({ role: 'local', remote: false }),
  getMachinesEvents: async () => ({ items: [] }),
}))

const { store } = await import('../store/index')
const { RemoteSection } = await import('./remote-section')
const { MachinesSection } = await import('./machines-section')
const { SyncPanel } = await import('./sync-panel')

const t = (key: RemoteKey): string => zh[key]

beforeEach(() => {
  vi.resetAllMocks()
  store.machines.reset()
  store.sync.reset()
  mocks.getSettings.mockResolvedValue({ enabled: true })
  mocks.postSettings.mockImplementation(async (body: { enabled: boolean }) => ({ enabled: body.enabled }))
  mocks.getMachines.mockResolvedValue({ items: [], discovered: [] })
  mocks.postMachines.mockResolvedValue({ ok: true })
  mocks.getSyncPreview.mockResolvedValue({ plugins: [], skills: [] })
})

afterEach(() => {
  cleanup()
})

describe('remoteSection 顶层骨架', () => {
  it('关闭总开关时收起 Tab 并展示关闭提示', async () => {
    mocks.getSettings.mockResolvedValue({ enabled: false })
    render(createElement(RemoteSection, { t }))

    await waitFor(() => {
      expect(screen.getByTestId('machines-disabled')).toBeTruthy()
    })
    expect(screen.queryByTestId('remote-tabs')).toBeNull()
  })

  it('开启总开关时展示下划线 Tab，且同步页无连接机器时可一键跳回连接 SSH', async () => {
    render(createElement(RemoteSection, { t }))

    await waitFor(() => {
      expect(screen.getByTestId('remote-tabs')).toBeTruthy()
    })

    fireEvent.click(screen.getByRole('tab', { name: zh['tabs.sync'] }))
    await waitFor(() => {
      expect(screen.getByTestId('sync-empty')).toBeTruthy()
    })

    fireEvent.click(screen.getByRole('button', { name: zh['sync.goConnect'] }))
    expect(screen.getByRole('tab', { name: zh['tabs.machines'] }).getAttribute('aria-selected')).toBe('true')
  })
})

describe('machinesSection 列表与统一弹窗表单', () => {
  it('自动升级期间持续显示版本与最新进度，不被上一次连接的日志覆盖', () => {
    store.machines.setEnabled(true, null)
    store.machines.commitList({
      machines: [{ id: 'build', name: 'Build', host: 'build.example', user: 'dev', port: 22, remotePort: 3080, hasPassword: false, hasPassphrase: false }],
      discovered: [],
      statuses: { build: { state: 'connecting', progress: { phase: 'installing', item: '0.3.0-alpha.1', log: '::dsh download dsh.zip' } } },
    })
    store.machines.appendLogs({ build: ['SSH timeout'] })
    render(createElement(MachinesSection, { t, bridge: { probe: async () => {}, openWindow: async () => {} } }))
    expect(screen.getByTestId('status-build').textContent).toBe('Upgrading DSH to 0.3.0-alpha.1 · dsh.zip')
  })

  it('从 SSH 配置发现的机器升级失败后可直接重装，不开放编辑', async () => {
    store.machines.setEnabled(true, null)
    store.machines.commitList({
      machines: [],
      discovered: [{ id: 'build', name: 'Build', host: 'build.example', user: 'dev', port: 22, remotePort: 3080, hasPassword: false, hasPassphrase: false }],
      statuses: { build: { state: 'given-up', lastError: 'disk full' } },
    })
    mocks.getCoreInstance.mockResolvedValue({ item: { verdict: 'match' } })
    render(createElement(MachinesSection, { t, bridge: { probe: async () => {}, openWindow: async () => {} } }))
    expect(screen.getByRole('alert').textContent).toBe('disk full')
    fireEvent.click(screen.getByLabelText(zh['machines.more']))
    expect(screen.queryByRole('menuitem', { name: zh['machines.edit'] })).toBeNull()
    fireEvent.click(screen.getByRole('menuitem', { name: zh['install.reinstall'] }))
    await waitFor(() => expect(mocks.postMachinesInstall).toHaveBeenCalledWith({ machineId: 'build', reinstall: true }))
  })

  it('展示等宽 user@host:port 副行，添加机器弹窗默认折叠高级项并可提交保存', async () => {
    store.machines.setEnabled(true, null)
    store.machines.commitList({
      machines: [{
        id: 'gpu',
        name: 'GPU Node',
        host: '10.0.0.8',
        port: 2222,
        user: 'root',
        hasPassword: false,
        hasPassphrase: false,
        remotePort: 3080,
      }],
      discovered: [],
      statuses: { gpu: { state: 'disconnected' } },
    })

    render(createElement(MachinesSection, { t, bridge: { probe: async () => {}, openWindow: async () => {} } }))

    expect(screen.getByTestId('endpoint-gpu').textContent).toBe('root@10.0.0.8:2222')

    fireEvent.click(screen.getByTestId('machines-add'))
    expect(screen.getByTestId('machine-form-add')).toBeTruthy()
    expect(screen.queryByTestId('machine-form-advanced')).toBeNull()

    fireEvent.click(screen.getByTestId('machine-form-advanced-toggle'))
    expect(screen.getByTestId('machine-form-advanced')).toBeTruthy()

    fireEvent.change(screen.getByLabelText(zh['form.host']), { target: { value: 'dev.example.com' } })
    fireEvent.click(screen.getByTestId('machine-form-submit'))

    await waitFor(() => {
      expect(mocks.postMachines).toHaveBeenCalledWith(expect.objectContaining({
        machineId: 'dev-example-com',
        row: expect.objectContaining({ host: 'dev.example.com', port: 22, remotePort: 3080 }),
      }))
    })
  })

  it('编辑带自定义高级配置的机器时自动展开高级区并保留原 ID', async () => {
    store.machines.setEnabled(true, null)
    store.machines.commitList({
      machines: [{
        id: 'prod',
        name: 'Prod',
        host: '10.0.0.9',
        port: 22,
        user: 'ops',
        hasPassword: true,
        hasPassphrase: false,
        remotePort: 4080,
        profileName: 'custom',
      }],
      discovered: [],
      statuses: { prod: { state: 'disconnected' } },
    })

    render(createElement(MachinesSection, { t, bridge: { probe: async () => {}, openWindow: async () => {} } }))

    fireEvent.click(screen.getByLabelText(zh['machines.more']))
    fireEvent.click(screen.getByRole('menuitem', { name: zh['machines.edit'] }))

    expect(screen.getByTestId('editor-prod')).toBeTruthy()
    expect(screen.getByTestId('machine-form-advanced')).toBeTruthy()

    fireEvent.change(screen.getByLabelText(zh['form.name']), { target: { value: 'Prod v2' } })
    fireEvent.click(screen.getByTestId('machine-form-submit'))

    await waitFor(() => {
      expect(mocks.postMachines).toHaveBeenCalledWith(expect.objectContaining({
        machineId: 'prod',
        row: expect.objectContaining({ name: 'Prod v2', remotePort: 4080, profileName: 'custom' }),
      }))
    })
  })

  it('未安装 DSH 时显示未安装状态与安装按钮，安装中实时展示最新一条裁剪日志且不提供展开面板', () => {
    store.machines.setEnabled(true, null)
    store.machines.commitList({
      machines: [{
        id: 'staging',
        name: 'Staging',
        host: '10.20.0.12',
        port: 2222,
        user: 'ops',
        hasPassword: false,
        hasPassphrase: false,
        remotePort: 3080,
      }],
      discovered: [],
      statuses: { staging: { state: 'disconnected', dshMissing: true } },
    })

    const { rerender } = render(createElement(MachinesSection, { t, bridge: { probe: async () => {}, openWindow: async () => {} } }))

    expect(screen.getByTestId('status-staging').textContent).toBe(zh['status.dshMissing'])
    expect(screen.getByTestId('install-action-staging').textContent).toBe(zh['install.action'])
    expect(screen.queryByRole('button', { name: zh['machines.connect'] })).toBeNull()
    expect(screen.queryByTestId('machine-log-toggle-staging')).toBeNull()

    store.machines.beginOp('staging', 'install')
    store.machines.appendLogs({ staging: ['[install] fetching runtime', '[install] extracting dsh-0.2.3.tar.gz'] })
    rerender(createElement(MachinesSection, { t, bridge: { probe: async () => {}, openWindow: async () => {} } }))

    expect(screen.getByTestId('status-staging').textContent).toBe('[install] extracting dsh-0.2.3.tar.gz')
  })
})

describe('syncPanel 下划线 Tab 分类与内联结果', () => {
  it('按插件与 Skill 下划线 Tab 切换，全选仅作用于当前 Tab 并支持半选态，内联展示失败输出与重试', async () => {
    store.machines.setEnabled(true, null)
    store.machines.commitList({
      machines: [{
        id: 'm1',
        name: 'Alpha',
        host: '10.0.0.1',
        port: 22,
        user: 'dev',
        hasPassword: false,
        hasPassphrase: false,
        remotePort: 3080,
      }],
      discovered: [],
      statuses: { m1: { state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4100' } },
    })
    mocks.getSyncPreview.mockResolvedValue({
      plugins: [
        { name: 'plugin-a', spec: 'plugin-a@1.0.0', syncable: true },
        { name: 'plugin-b', spec: 'plugin-b@2.0.0', syncable: true },
        { name: 'plugin-local', spec: 'file:./local', syncable: false, reason: '本地路径' },
      ],
      skills: [
        { name: 'skill-a', root: '~/.dsh/skills' },
      ],
    })
    mocks.postSyncApply.mockResolvedValue({
      items: [
        { kind: 'plugin', name: 'plugin-a', ok: false, error: 'install failed', log: 'npm ERR! 404' },
        { kind: 'skill', name: 'skill-a', root: '~/.dsh/skills', ok: true },
      ],
    })

    render(createElement(SyncPanel, { t }))

    await waitFor(() => {
      expect(screen.getByTestId('sync-row-plugin-a')).toBeTruthy()
    })

    const selectAll = screen.getByTestId('sync-select-all').querySelector('input') as HTMLInputElement
    expect(selectAll.checked).toBe(true)

    const pluginBCheckbox = screen.getByTestId('sync-row-plugin-b').querySelector('input') as HTMLInputElement
    fireEvent.click(pluginBCheckbox)
    expect(selectAll.indeterminate).toBe(true)

    fireEvent.click(screen.getByRole('tab', { name: /Skill/ }))
    expect(screen.getByTestId('sync-row-skill-a')).toBeTruthy()
    expect(selectAll.checked).toBe(true)
    expect(selectAll.indeterminate).toBe(false)

    fireEvent.click(screen.getByRole('tab', { name: /插件/ }))
    fireEvent.click(screen.getByTestId('sync-apply'))

    await waitFor(() => {
      expect(screen.getByTestId('sync-retry')).toBeTruthy()
    })
    expect(screen.getByTestId('sync-result-plugin-a').getAttribute('data-ok')).toBe('false')
    expect(screen.getByTestId('sync-result-plugin-a').textContent).toBe('install failed')
  })
})
