import type { ComponentType, CSSProperties, ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import type { MachineBusyOp } from '../store/modules/machines.types'
import type { InstallResult, MachineLifecycleState, MachineRow, MachineStatus } from '../types/index'
import { Action, ArrowRotateRight, Button, CirclePlay, EllipsisVertical, Icon, Menu, PersonPencil, PlugConnection, Server, StateDot, Text, TrashBin } from 'dsh-tauri-ui/client'
import { useState } from 'react'
import { DEFAULT_SSH_PORT } from '../../shared/constants'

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
  editable: boolean
  status: MachineStatus | undefined
  busy: MachineBusyOp | undefined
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

const STATUS_KEY_OF: Record<MachineLifecycleState, RemoteKey> = {
  'disconnected': 'status.disconnected',
  'testing': 'status.testing',
  'connecting': 'status.connecting',
  'connected': 'status.connected',
  'reconnecting': 'status.reconnecting',
  'given-up': 'status.givenUp',
}

function endpointOf(row: MachineRow): string {
  const userHost = row.user === '' ? row.host : `${row.user}@${row.host}`
  return row.port === DEFAULT_SSH_PORT ? userHost : `${userHost}:${row.port}`
}

function latestLogLineOf(lines: readonly string[], fallback: string | undefined): string | undefined {
  for (let index = lines.length - 1; index >= 0; index -= 1) {
    const trimmed = lines[index]?.trim()
    if (trimmed !== undefined && trimmed !== '')
      return trimmed
  }
  if (fallback === undefined)
    return undefined
  const fallbackLines = fallback.split(/\r?\n/u)
  for (let index = fallbackLines.length - 1; index >= 0; index -= 1) {
    const trimmed = fallbackLines[index]?.trim()
    if (trimmed !== undefined && trimmed !== '')
      return trimmed
  }
  return undefined
}

type StatusIndicator
  = | { kind: 'dot', dot: 'done' | 'ongoing' | 'error', label: string, tone: string }
    | { kind: 'warn', label: string }

function activeStatusOf(
  status: MachineStatus | undefined,
  busy: MachineBusyOp | undefined,
  latestLog: string | undefined,
  t: (key: RemoteKey) => string,
): StatusIndicator | undefined {
  if (busy === 'install') {
    return {
      kind: 'dot',
      dot: 'ongoing',
      label: latestLog ?? t('progress.installing'),
      tone: 'text-tertiary',
    }
  }
  if (status === undefined)
    return undefined
  if (status.state === 'connected')
    return { kind: 'dot', dot: 'done', label: t('status.connected'), tone: 'text-success' }
  if (status.state === 'given-up')
    return { kind: 'dot', dot: 'error', label: t('status.givenUp'), tone: 'text-error' }
  const inFlight = status.state === 'connecting' || status.state === 'testing' || status.state === 'reconnecting'
  const progress = status.progress
  if (inFlight && progress?.phase === 'installing' && progress.item !== undefined) {
    const title = t('progress.upgrading').replace('{version}', progress.item)
    const line = latestLogLineOf([], progress.log)?.replace(/^::dsh \w+ /u, '')
    return { kind: 'dot', dot: 'ongoing', label: line ? `${title} · ${line}` : title, tone: 'text-tertiary' }
  }
  if (inFlight && latestLog !== undefined)
    return { kind: 'dot', dot: 'ongoing', label: latestLog, tone: 'text-tertiary' }
  if (progress !== undefined) {
    const label = t(`progress.${progress.phase}`)
      .replace('{attempt}', String(progress.attempt ?? '?'))
      .replace('{total}', String(progress.total ?? '?'))
    return { kind: 'dot', dot: 'ongoing', label, tone: 'text-tertiary' }
  }
  if (status.state === 'reconnecting' && status.nextRetryAt !== undefined) {
    const seconds = Math.max(0, Math.ceil((status.nextRetryAt - Date.now()) / 1000))
    const label = seconds <= 0
      ? t('status.retryNow')
      : t('status.retryIn').replace('{seconds}', String(seconds))
    return { kind: 'dot', dot: 'ongoing', label, tone: 'text-tertiary' }
  }
  if (inFlight)
    return { kind: 'dot', dot: 'ongoing', label: t(STATUS_KEY_OF[status.state]), tone: 'text-tertiary' }
  if (status.dshMissing === true)
    return { kind: 'warn', label: t('status.dshMissing') }
  return undefined
}

function installNoteOf(result: InstallResult, t: (key: RemoteKey) => string): string {
  if (result.credentialsError !== undefined)
    return t('install.doneError') + result.credentialsError
  return result.credentialsCopied ? t('install.doneCopied') : t('install.doneNoKey')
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
  editable,
  status,
  busy,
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
  const needsInstall = !connected && status?.dshMissing === true
  const tintColor = row.color === undefined || row.color === '' ? undefined : row.color
  const displayName = row.name === '' ? row.id : row.name
  const latestLog = latestLogLineOf(logLines, status?.progress?.log)
  const activeStatus = activeStatusOf(status, busy, latestLog, t)

  const iconStyle: CSSProperties | undefined = tintColor === undefined
    ? undefined
    : {
        color: tintColor,
        backgroundColor: `color-mix(in srgb, ${tintColor} 12%, transparent)`,
        borderColor: `color-mix(in srgb, ${tintColor} 28%, transparent)`,
      }

  const menuItems: RowMenuItem[] = [
    { key: 'test', label: t('machines.test'), icon: CirclePlay, disabled: busy !== undefined || held, onSelect: () => onTest(row.id) },
    ...connected
      ? [{ key: 'disconnect', label: t('machines.disconnect'), icon: PlugConnection, disabled: busy !== undefined, onSelect: () => onDisconnect(row.id) }]
      : [],
    { key: 'reinstall', label: t('install.reinstall'), icon: ArrowRotateRight, disabled: busy !== undefined || held, onSelect: () => onInstall(row.id, true) },
    ...editable
      ? [
          { key: 'edit', label: t('machines.edit'), icon: PersonPencil, disabled: busy !== undefined, onSelect: () => onEdit?.(row) },
          { key: 'remove', label: t('machines.remove'), icon: TrashBin, danger: true, disabled: busy !== undefined, onSelect: () => onRemove?.(row) },
        ]
      : [],
  ]

  return (
    <li
      className="flex flex-col gap-[8px] border-l-2 border-l-transparent px-[16px] py-[12px] [&+&]:border-t [&+&]:border-t-border-l2"
      data-testid={`machine-${row.id}`}
      style={row.tintBorder === true && tintColor !== undefined ? { borderLeftColor: tintColor } : undefined}
    >
      <div className="flex items-center gap-[12px]">
        <span
          className="inline-flex h-[32px] w-[32px] shrink-0 items-center justify-center rounded-[8px] border border-border-l2 bg-module-platform text-secondary"
          style={iconStyle}
          aria-hidden="true"
        >
          <Icon size={15} as={Server} />
        </span>

        <div className="flex min-w-0 flex-1 flex-col gap-[2px]">
          <span className="truncate text-[14px] leading-[20px] font-medium text-primary">{displayName}</span>
          <div className="flex min-w-0 items-center gap-[6px] text-[12px] leading-[18px] text-tertiary">
            <span className="truncate font-mono" data-testid={`endpoint-${row.id}`}>{endpointOf(row)}</span>
            {row.profileName !== undefined && row.profileName !== '' && row.profileName !== 'remote'
              ? (
                  <>
                    <span aria-hidden="true">·</span>
                    <span className="shrink-0 font-mono">{row.profileName}</span>
                  </>
                )
              : null}
          </div>
        </div>

        <div className="ml-auto flex shrink-0 items-center gap-[10px]">
          {activeStatus !== undefined
            ? activeStatus.kind === 'warn'
              ? (
                  <span className="inline-flex max-w-[220px] items-center gap-[6px] text-[12px] leading-[18px] text-warn" title={activeStatus.label} data-testid={`status-${row.id}`}>
                    <span className="inline-block h-[6px] w-[6px] shrink-0 rounded-full bg-warn" aria-hidden="true" />
                    <span className="truncate">{activeStatus.label}</span>
                  </span>
                )
              : (
                  <span className={`inline-flex max-w-[240px] items-center gap-[6px] text-[12px] leading-[18px] ${activeStatus.tone}`} title={activeStatus.label} data-testid={`status-${row.id}`}>
                    <StateDot state={activeStatus.dot} size={6} />
                    <span className="truncate">{activeStatus.label}</span>
                  </span>
                )
            : null}

          <div className="flex items-center gap-[4px]">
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
              : needsInstall
                ? (
                    <Button variant="primary" size="sm" disabled={busy !== undefined || held} title={t('install.hint')} data-testid={`install-action-${row.id}`} onClick={() => onInstall(row.id, false)}>
                      {t('install.action')}
                    </Button>
                  )
                : (
                    <Button variant="primary" size="sm" disabled={busy !== undefined || held} onClick={() => onConnect(row.id)}>
                      {t('machines.connect')}
                    </Button>
                  )}
            <RowMenu t={t} items={menuItems} />
          </div>
        </div>
      </div>

      {status?.lastError !== undefined
        ? (
            <div className="pl-[44px]">
              <Text size="xs" tone="error" role="alert">{status.lastError}</Text>
            </div>
          )
        : null}

      {bridgeError !== undefined
        ? (
            <div className="pl-[44px]" data-testid={`bridge-error-${row.id}`}>
              <Text size="xs" tone="error" role="alert">
                {t('machines.bridgeError')}
                {bridgeError}
              </Text>
            </div>
          )
        : null}

      {installResult !== undefined
        ? (
            <div className="pl-[44px]" data-testid={`install-note-${row.id}`}>
              <Text size="xs" tone={installResult.credentialsError === undefined ? 'success' : 'error'}>
                {installNoteOf(installResult, t)}
              </Text>
            </div>
          )
        : null}
    </li>
  )
}
