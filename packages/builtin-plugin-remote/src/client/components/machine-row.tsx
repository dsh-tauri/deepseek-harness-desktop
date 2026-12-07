import type { ComponentType, ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import type { MachineBusyOp } from '../store/modules/machines.types'
import type { InstallResult, MachineLifecycleState, MachineRow, MachineStatus, ProgressPhase } from '../types/index'
import { Action, ArrowRotateRight, Button, CirclePlay, EllipsisVertical, Icon, Menu, Notice, PersonPencil, PlugConnection, StateDot, Tag, Text, TrashBin } from 'dsh-tauri-ui/client'
import { useState } from 'react'
import { DEFAULT_SSH_PORT } from '../../shared/constants'

type DotState = 'done' | 'ongoing' | 'error' | 'idle'

interface RowMenuItem {
  key: string
  label: string
  icon: ComponentType
  danger?: boolean
  disabled?: boolean
  onSelect: () => void
}

export interface MachineRowItemProps {
  row: MachineRow
  tag?: string
  editable: boolean
  status: MachineStatus | undefined
  busy: MachineBusyOp | undefined
  trail: readonly ProgressPhase[]
  logLines: readonly string[]
  bridgeOpen: boolean
  bridgePending: boolean
  opening: boolean
  bridgeError: string | undefined
  installResult: InstallResult | undefined
  t: (key: RemoteKey) => string
  onTest: (id: string) => void
  onConnect: (id: string) => void
  onDisconnect: (id: string) => void
  onOpen: (id: string) => void
  onInstall: (id: string, reinstall: boolean) => void
  onEdit?: (row: MachineRow) => void
  onRemove?: (row: MachineRow) => void
}

const STEP_KEY_OF: Record<ProgressPhase, RemoteKey> = {
  handshake: 'step.handshake',
  installing: 'step.installing',
  starting: 'step.starting',
  probing: 'step.probing',
  syncing: 'step.syncing',
}

const STATUS_KEY_OF: Record<MachineLifecycleState, RemoteKey> = {
  'disconnected': 'status.disconnected',
  'testing': 'status.testing',
  'connecting': 'status.connecting',
  'connected': 'status.connected',
  'reconnecting': 'status.reconnecting',
  'given-up': 'status.givenUp',
}

function dotStateOf(status: MachineStatus | undefined): DotState {
  if (status?.state === 'connected')
    return 'done'
  if (status?.state === 'connecting' || status?.state === 'testing' || status?.state === 'reconnecting')
    return 'ongoing'
  if (status?.state === 'given-up')
    return 'error'
  return 'idle'
}

function endpointOf(row: MachineRow): string {
  const userHost = row.user === '' ? row.host : `${row.user}@${row.host}`
  return row.port === DEFAULT_SSH_PORT ? userHost : `${userHost}:${row.port}`
}

function statusDetailOf(status: MachineStatus | undefined, t: (key: RemoteKey) => string): string | undefined {
  const progress = status?.progress
  if (progress !== undefined) {
    return t(`progress.${progress.phase}`)
      .replace('{attempt}', String(progress.attempt ?? '?'))
      .replace('{total}', String(progress.total ?? '?'))
  }
  if (status?.state === 'reconnecting' && status.nextRetryAt !== undefined) {
    const seconds = Math.max(0, Math.ceil((status.nextRetryAt - Date.now()) / 1000))
    return seconds <= 0
      ? t('status.retryNow')
      : t('status.retryIn').replace('{seconds}', String(seconds))
  }
  if (status?.state === 'connecting' || status?.state === 'testing' || status?.state === 'reconnecting')
    return t(STATUS_KEY_OF[status.state])
  return undefined
}

function installNoteOf(result: InstallResult, t: (key: RemoteKey) => string): string {
  if (result.credentialsError !== undefined)
    return t('install.doneError') + result.credentialsError
  return result.credentialsCopied ? t('install.doneCopied') : t('install.doneNoKey')
}

function StateDotOf({ status }: { status: MachineStatus | undefined }): ReactNode {
  const state = dotStateOf(status)
  if (state === 'idle')
    return <span className="inline-block h-[8px] w-[8px] shrink-0 rounded-full bg-border-l4" data-state="idle" aria-hidden="true" />
  return <StateDot state={state} size={8} />
}

function StepRail({ trail, t }: { trail: readonly ProgressPhase[], t: (key: RemoteKey) => string }): ReactNode {
  if (trail.length === 0)
    return null
  const current = trail[trail.length - 1]
  return (
    <ol className="m-0 inline-flex shrink-0 list-none gap-[4px] p-0" data-testid="step-rail">
      {trail.map(phase => (
        <li key={phase}>
          <Tag variant="status" tone={phase === current ? 'info' : 'outline'}>
            {t(STEP_KEY_OF[phase])}
          </Tag>
        </li>
      ))}
    </ol>
  )
}

function LogStream({ id, lines, fallback, t }: { id: string, lines: readonly string[], fallback: string | undefined, t: (key: RemoteKey) => string }): ReactNode {
  const [open, setOpen] = useState(false)
  const output = lines.length > 0 ? lines.join('\n') : (fallback ?? '')
  if (output === '')
    return null
  return (
    <div className="flex flex-col gap-[6px]">
      <div className="flex items-center gap-[8px]">
        <button
          type="button"
          className="cursor-pointer border-0 bg-transparent p-0 [font-family:inherit] text-[12px] leading-[18px] text-tertiary hover:text-primary"
          aria-expanded={open}
          data-testid={`machine-log-toggle-${id}`}
          onClick={() => setOpen(previous => !previous)}
        >
          {open ? t('machines.logHide') : t('machines.logShow')}
        </button>
      </div>
      {open
        ? (
            <pre className="m-0 max-h-[160px] overflow-auto rounded-[8px] border border-border-l2 bg-layer-1 p-[10px] font-mono text-[11px] leading-[16px] whitespace-pre-wrap text-secondary [overflow-wrap:anywhere]" data-testid={`machine-log-${id}`}>
              {output}
            </pre>
          )
        : null}
    </div>
  )
}

function RowMenu({ t, items }: { t: (key: RemoteKey) => string, items: readonly RowMenuItem[] }): ReactNode {
  const [open, setOpen] = useState(false)
  if (items.length === 0)
    return null
  return (
    <Menu
      open={open}
      onClose={() => setOpen(false)}
      onSelect={(id) => {
        setOpen(false)
        items.find(item => item.key === id)?.onSelect()
      }}
      items={items.map(item => ({
        id: item.key,
        label: item.label,
        icon: <Icon size={14} as={item.icon} />,
        danger: item.danger === true,
        disabled: item.disabled === true,
      }))}
      portal
      align="end"
      anchor={(
        <Action
          variant="action"
          icon={<Icon size={14} as={EllipsisVertical} />}
          aria-label={t('machines.more')}
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={() => setOpen(previous => !previous)}
        />
      )}
    />
  )
}

export function MachineRowItem({
  row,
  tag,
  editable,
  status,
  busy,
  trail,
  logLines,
  bridgeOpen,
  bridgePending,
  opening,
  bridgeError,
  installResult,
  t,
  onTest,
  onConnect,
  onDisconnect,
  onOpen,
  onInstall,
  onEdit,
  onRemove,
}: MachineRowItemProps): ReactNode {
  const connected = status?.state === 'connected'
  const held = status?.state === 'connecting' || status?.state === 'testing' || status?.state === 'reconnecting'
  const tintColor = row.color === undefined || row.color === '' ? undefined : row.color
  const displayName = row.name === '' ? row.id : row.name
  const detail = statusDetailOf(status, t)

  const menuItems: RowMenuItem[] = [
    { key: 'test', label: t('machines.test'), icon: CirclePlay, disabled: busy !== undefined || held, onSelect: () => onTest(row.id) },
    ...connected
      ? [{ key: 'disconnect', label: t('machines.disconnect'), icon: PlugConnection, disabled: busy !== undefined, onSelect: () => onDisconnect(row.id) }]
      : [],
    ...editable
      ? [
          { key: 'reinstall', label: t('install.reinstall'), icon: ArrowRotateRight, disabled: busy !== undefined || held, onSelect: () => onInstall(row.id, true) },
          { key: 'edit', label: t('machines.edit'), icon: PersonPencil, disabled: busy !== undefined, onSelect: () => onEdit?.(row) },
          { key: 'remove', label: t('machines.remove'), icon: TrashBin, danger: true, disabled: busy !== undefined, onSelect: () => onRemove?.(row) },
        ]
      : [],
  ]

  const statusBadge = connected
    ? <Tag variant="status" tone="info">{t('status.connected')}</Tag>
    : status?.state === 'given-up'
      ? <Tag variant="status" tone="danger">{t('status.givenUp')}</Tag>
      : null

  return (
    <li
      className="flex flex-col gap-[10px] border-l-2 border-l-transparent px-[16px] py-[12px] [&+&]:border-t [&+&]:border-t-border-l2"
      data-testid={`machine-${row.id}`}
      style={row.tintBorder === true && tintColor !== undefined ? { borderLeftColor: tintColor } : undefined}
    >
      <div className="flex items-center gap-[12px]">
        <div className="flex min-w-0 flex-1 flex-col gap-[2px]">
          <div className="flex min-w-0 flex-wrap items-center gap-[6px]">
            <StateDotOf status={status} />
            {tintColor !== undefined
              ? <span className="inline-block h-[10px] w-[10px] shrink-0 rounded-full shadow-[inset_0_0_0_1px_rgba(0,0,0,0.12)]" style={{ background: tintColor }} aria-hidden="true" />
              : null}
            <span className="truncate text-[14px] leading-[20px] font-medium text-primary">{displayName}</span>
            {tag !== undefined
              ? <Tag tone="neutral" data-testid={`tag-${row.id}`}>{tag}</Tag>
              : null}
            {statusBadge}
            <StepRail trail={trail} t={t} />
          </div>
          <div className="flex min-w-0 items-center gap-[6px] pl-[14px] text-[12px] leading-[18px] text-tertiary">
            <span className="truncate font-mono" data-testid={`endpoint-${row.id}`}>{endpointOf(row)}</span>
            {row.profileName !== undefined && row.profileName !== '' && row.profileName !== 'remote'
              ? (
                  <>
                    <span aria-hidden="true">·</span>
                    <span className="shrink-0 font-mono">{row.profileName}</span>
                  </>
                )
              : null}
            {detail !== undefined
              ? (
                  <>
                    <span aria-hidden="true">·</span>
                    <span className="truncate text-secondary" data-testid={`status-${row.id}`}>{detail}</span>
                  </>
                )
              : null}
          </div>
        </div>

        <div className="ml-auto flex shrink-0 items-center gap-[6px]">
          {connected
            ? (
                bridgeOpen
                  ? (
                      <Button variant="primary" size="sm" disabled={busy !== undefined || opening} title={t('machines.openTip')} onClick={() => onOpen(row.id)}>
                        {opening ? t('machines.opening') : t('machines.open')}
                      </Button>
                    )
                  : bridgePending
                    ? (
                        <Button variant="primary" size="sm" disabled>
                          {t('machines.open')}
                        </Button>
                      )
                    : null
              )
            : (
                <Button variant="primary" size="sm" disabled={busy !== undefined || held} onClick={() => onConnect(row.id)}>
                  {t('machines.connect')}
                </Button>
              )}
          <RowMenu t={t} items={menuItems} />
        </div>
      </div>

      {status?.dshMissing === true
        ? (
            <Notice kind="info" className="items-center justify-between gap-[12px]" data-testid="install-panel-missing">
              <Text size="xs" tone="secondary" className="min-w-0 flex-1">{t('install.hint')}</Text>
              <Button variant="primary" size="sm" className="shrink-0" disabled={busy !== undefined || held} onClick={() => onInstall(row.id, false)}>
                {t('install.action')}
              </Button>
            </Notice>
          )
        : null}

      {status?.lastError !== undefined
        ? (
            <Notice kind="error" role="alert">
              <Text size="xs" tone="error" className="min-w-0 flex-1">{status.lastError}</Text>
            </Notice>
          )
        : null}

      {bridgeError !== undefined
        ? (
            <Notice kind="error" role="alert" data-testid={`bridge-error-${row.id}`}>
              <Text size="xs" tone="error" className="min-w-0 flex-1">
                {t('machines.bridgeError')}
                {bridgeError}
              </Text>
            </Notice>
          )
        : null}

      {installResult !== undefined
        ? (
            <Notice kind={installResult.credentialsError === undefined ? 'ok' : 'error'} data-testid={`install-note-${row.id}`}>
              <Text size="xs" tone={installResult.credentialsError === undefined ? 'success' : 'error'} className="min-w-0 flex-1">
                {installNoteOf(installResult, t)}
              </Text>
            </Notice>
          )
        : null}

      <LogStream id={row.id} lines={logLines} fallback={status?.progress?.log} t={t} />
    </li>
  )
}
