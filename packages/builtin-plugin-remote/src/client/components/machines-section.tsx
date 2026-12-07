import type { ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import type { MachinesNotice } from '../store/modules/machines.types'
import type { MachineRow, RemoteBridge, SecretValues } from '../types/index'
import { Action, ArrowRotateRight, Button, Icon, Modal, Notice, Plus, Text, Toast, TriangleExclamation } from 'dsh-tauri-ui/client'
import { useMount, useStore, useWatchImmediate } from 'dsh-tauri/client'
import { useState } from 'react'
import { messageOf } from '../../shared/error'
import { desktopBridge } from '../service/bridge'
import * as service from '../service/machines'
import { store } from '../store/index'
import { errorTextOf } from '../utils/error'
import { MachineFormModal } from './machine-form-modal'
import { MachineRowItem } from './machine-row'

interface MachinesSectionProps {
  t: (key: RemoteKey) => string
  bridge?: RemoteBridge
}

type FormModalState
  = | { kind: 'add' }
    | { kind: 'edit', row: MachineRow }

interface ReinstallTarget {
  id: string
  actual?: string | undefined
  expected: string
}

function noticeTextOf(notice: MachinesNotice, t: (key: RemoteKey) => string): string {
  if (notice.kind === 'text')
    return notice.text
  let text = t(notice.key)
  for (const [name, value] of Object.entries(notice.params ?? {}))
    text = text.replace(`{${name}}`, String(value))
  return text
}

export function MachinesSection({ t, bridge = desktopBridge }: MachinesSectionProps): ReactNode {
  const state = useStore(store.machines)
  const [formState, setFormState] = useState<FormModalState | null>(null)
  const [formSaving, setFormSaving] = useState(false)
  const [availability, setAvailability] = useState<'desktop' | 'web' | 'unknown'>(() => bridge?.probe === undefined ? 'web' : 'unknown')
  const [bridgeErrors, setBridgeErrors] = useState<Record<string, string>>({})
  const [openingId, setOpeningId] = useState<string | null>(null)
  const [removeTarget, setRemoveTarget] = useState<MachineRow | null>(null)
  const [reinstallTarget, setReinstallTarget] = useState<ReinstallTarget | null>(null)

  useWatchImmediate(state.enabled, (enabled) => {
    if (enabled === true && store.machines.status === 'idle')
      void service.load()
  })

  useMount(() => {
    const probe = bridge?.probe
    if (probe === undefined)
      return
    let active = true
    probe().then(
      () => {
        if (active)
          setAvailability('desktop')
      },
      () => {
        if (active)
          setAvailability('web')
      },
    )
    return () => {
      active = false
    }
  })

  const submitForm = async (row: MachineRow, secrets: SecretValues): Promise<void> => {
    setFormSaving(true)
    const result = await service.saveMachine({ machine: row, secrets })
    setFormSaving(false)
    if (result.ok)
      setFormState(null)
  }

  const requestInstall = (id: string, reinstall: boolean): void => {
    if (!reinstall) {
      void service.install({ machineId: id, reinstall: false })
      return
    }
    void service.profileMismatchOf(id).then((mismatch) => {
      if (mismatch !== undefined) {
        setReinstallTarget({ id, actual: mismatch.actual, expected: mismatch.expected })
        return
      }
      void service.install({ machineId: id, reinstall: true })
    }).catch(() => {
      void service.install({ machineId: id, reinstall: true })
    })
  }

  const confirmReinstall = (): void => {
    if (reinstallTarget === null)
      return
    const { id } = reinstallTarget
    setReinstallTarget(null)
    void service.install({ machineId: id, reinstall: true, ackProfileMismatch: true })
  }

  const confirmRemove = (): void => {
    if (removeTarget === null)
      return
    const { id } = removeTarget
    setRemoveTarget(null)
    void service.remove({ machineId: id })
  }

  const openRemoteWindow = (id: string): void => {
    const url = state.statuses[id]?.tunnelBaseUrl
    if (url === undefined || openingId !== null)
      return
    setOpeningId(id)
    bridge.openWindow(id, url).then(
      () => {
        setBridgeErrors((previous) => {
          if (previous[id] === undefined)
            return previous
          const next = { ...previous }
          delete next[id]
          return next
        })
      },
      (error: unknown) => {
        setBridgeErrors(previous => ({ ...previous, [id]: messageOf(error) }))
      },
    ).finally(() => setOpeningId(null))
  }

  const bridgeOpen = availability === 'desktop'
  const bridgePending = availability === 'unknown'
  const totalCount = state.machines.length + state.discovered.length

  return (
    <div className="flex flex-col gap-[14px] text-primary" data-testid="machines-section">
      <div className="flex items-center justify-between gap-[12px]">
        <span className="text-[12px] leading-[18px] text-tertiary tabular-nums">
          {totalCount > 0 ? totalCount : ''}
        </span>
        <div className="flex items-center gap-[8px]">
          <Action
            variant="toolbar"
            icon={<Icon as={ArrowRotateRight} />}
            aria-label={t('refresh')}
            title={t('refresh')}
            disabled={state.status === 'loading'}
            onClick={() => void service.load()}
          />
          <Button
            variant="primary"
            size="sm"
            icon={<Icon as={Plus} />}
            disabled={state.status === 'loading'}
            data-testid="machines-add"
            onClick={() => setFormState({ kind: 'add' })}
          >
            {t('machines.add')}
          </Button>
        </div>
      </div>

      {state.error !== null
        ? (
            <Notice kind="error" className="items-center justify-between gap-[12px]" role="alert">
              <Text size="xs" tone="error" className="min-w-0 flex-1">{errorTextOf(state.error, t)}</Text>
              {state.status === 'error'
                ? <Button variant="outline" size="sm" onClick={() => void service.load()}>{t('refresh')}</Button>
                : null}
            </Notice>
          )
        : null}

      {state.status === 'loading' && totalCount === 0
        ? <Text size="sm" tone="tertiary">{t('loading')}</Text>
        : null}

      {state.status === 'ready' && totalCount === 0
        ? (
            <div className="rounded-[12px] border border-dashed border-border-l3 px-[20px] py-[28px] text-center" data-testid="machines-empty">
              <Text size="sm" tone="tertiary">{t('machines.empty')}</Text>
            </div>
          )
        : null}

      {state.machines.length > 0
        ? (
            <section className="flex flex-col gap-[8px]">
              {state.discovered.length > 0
                ? <h3 className="m-0 px-[2px] text-[12px] leading-[18px] font-medium text-secondary">{t('machines.mine')}</h3>
                : null}
              <ul className="m-0 flex list-none flex-col overflow-hidden rounded-[12px] border border-border-l2 bg-layer-3 p-0">
                {state.machines.map(row => (
                  <MachineRowItem
                    key={row.id}
                    row={row}
                    editable
                    status={state.statuses[row.id]}
                    busy={state.busy[row.id]}
                    trail={state.trails[row.id] ?? []}
                    logLines={state.logs[row.id] ?? []}
                    bridgeOpen={bridgeOpen}
                    bridgePending={bridgePending}
                    opening={openingId === row.id}
                    bridgeError={bridgeErrors[row.id]}
                    installResult={state.installResults[row.id]}
                    t={t}
                    onTest={id => void service.test({ machineId: id })}
                    onConnect={id => void service.connect({ machineId: id })}
                    onDisconnect={id => void service.disconnect({ machineId: id })}
                    onOpen={openRemoteWindow}
                    onInstall={requestInstall}
                    onEdit={target => setFormState({ kind: 'edit', row: target })}
                    onRemove={target => setRemoveTarget(target)}
                  />
                ))}
              </ul>
            </section>
          )
        : null}

      {state.discovered.length > 0
        ? (
            <section className="flex flex-col gap-[8px]">
              <h3 className="m-0 px-[2px] text-[12px] leading-[18px] font-medium text-secondary">{t('machines.configHosts')}</h3>
              <ul className="m-0 flex list-none flex-col overflow-hidden rounded-[12px] border border-border-l2 bg-layer-3 p-0">
                {state.discovered.map(row => (
                  <MachineRowItem
                    key={row.id}
                    row={row}
                    tag={t('machines.configTag')}
                    editable={false}
                    status={state.statuses[row.id]}
                    busy={state.busy[row.id]}
                    trail={state.trails[row.id] ?? []}
                    logLines={state.logs[row.id] ?? []}
                    bridgeOpen={bridgeOpen}
                    bridgePending={bridgePending}
                    opening={openingId === row.id}
                    bridgeError={bridgeErrors[row.id]}
                    installResult={state.installResults[row.id]}
                    t={t}
                    onTest={id => void service.test({ machineId: id })}
                    onConnect={id => void service.connect({ machineId: id })}
                    onDisconnect={id => void service.disconnect({ machineId: id })}
                    onOpen={openRemoteWindow}
                    onInstall={requestInstall}
                  />
                ))}
              </ul>
            </section>
          )
        : null}

      {formState !== null
        ? (
            <MachineFormModal
              key={formState.kind === 'edit' ? formState.row.id : 'add'}
              mode={formState.kind}
              {...formState.kind === 'edit' ? { initial: formState.row } : {}}
              takenIds={new Set(state.machines.map(row => row.id))}
              saving={formSaving}
              t={t}
              onSubmit={(row, secrets) => void submitForm(row, secrets)}
              onClose={() => {
                if (!formSaving)
                  setFormState(null)
              }}
            />
          )
        : null}

      <Modal
        open={removeTarget !== null}
        onClose={() => setRemoveTarget(null)}
        title={t('remove.title')}
        closeLabel={t('cancel')}
        description={removeTarget === null ? '' : t('remove.desc').replace('{name}', removeTarget.name === '' ? removeTarget.id : removeTarget.name)}
        footer={(
          <>
            <Button variant="ghost" onClick={() => setRemoveTarget(null)}>{t('cancel')}</Button>
            <Button variant="danger" onClick={confirmRemove}>{t('remove.ok')}</Button>
          </>
        )}
      />

      <Modal
        open={reinstallTarget !== null}
        onClose={() => setReinstallTarget(null)}
        title={t('reinstall.title')}
        closeLabel={t('cancel')}
        description={reinstallTarget === null
          ? ''
          : reinstallTarget.actual === undefined
            ? t('reinstall.unknown')
            : t('reinstall.desc')
                .replace('{actual}', reinstallTarget.actual)
                .replace('{expected}', reinstallTarget.expected)}
        footer={(
          <>
            <Button variant="ghost" onClick={() => setReinstallTarget(null)}>{t('cancel')}</Button>
            <Button variant="danger" onClick={confirmReinstall}>{t('reinstall.ok')}</Button>
          </>
        )}
      />

      {state.notice !== null
        ? (
            <Toast
              key={state.notice.seq}
              text={noticeTextOf(state.notice, t)}
              icon={state.notice.ok ? undefined : <Icon as={TriangleExclamation} />}
              onDone={() => store.machines.clearNotice()}
            />
          )
        : null}
    </div>
  )
}
