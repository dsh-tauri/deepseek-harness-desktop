import { ArrowUpRightFromSquare, ArrowUpToLine, Gear, Globe, House, Power, Server } from '@gravity-ui/icons'
import { Button, Description, Dropdown, Label } from '@heroui/react'
import { useWatch } from '@reause/core'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { cn } from 'tailwind-variants'
import { dotClassOf, remoteViewOf, useRemote } from '@/hooks/use-remote'
import { useRemoteDevices } from '@/hooks/use-remote-devices'
import { Loadable } from '@/layout/startup/loadable'
import { toast } from '@/utils/toast'
import { ConnectDialog } from './connect-dialog'
import { remoteMachineSubtitleOf } from './machine.utils'

function WindowActions({ current, opening, disabled, onOpen }: {
  current: boolean
  opening: boolean
  disabled: boolean
  onOpen: () => void
}) {
  const { t } = useTranslation()
  return (
    <span className="ml-auto flex shrink-0 items-center gap-2">
      <If cond={current}>
        <Description>{t('remote.current')}</Description>
      </If>
      <button
        type="button"
        aria-label={t('remote.open_new_window')}
        aria-busy={opening}
        aria-disabled={disabled}
        className={cn(
          'inline-flex size-6 items-center justify-center rounded-md text-muted hover:bg-panel2 hover:text-ink',
          opening ? 'cursor-progress opacity-60' : 'cursor-pointer',
        )}
        onPointerDown={e => e.stopPropagation()}
        onPointerUp={e => e.stopPropagation()}
        onClick={(e) => {
          e.stopPropagation()
          if (!disabled)
            onOpen()
        }}
        onKeyDown={(e) => {
          if (e.key !== 'Enter' && e.key !== ' ')
            return
          e.preventDefault()
          e.stopPropagation()
          if (!disabled && !e.repeat)
            onOpen()
        }}
        onKeyUp={(e) => {
          if (e.key === 'Enter' || e.key === ' ')
            e.stopPropagation()
        }}
      >
        <ArrowUpRightFromSquare className="size-3.5" />
      </button>
    </span>
  )
}

export function RemoteSwitcher({ onChange, visible = true, onManage, onSync }: {
  onChange: (url: string, tint: string | null) => void
  visible?: boolean
  onManage?: () => void
  onSync?: () => void
}) {
  const { t } = useTranslation()
  const remote = useRemote()
  const { machines, available, enabled, pendingId, activeId } = remote
  const { devices, current: device, activeId: remoteId, pending, select, createWindow, onOpenChange } = useRemoteDevices(visible, activeId, remote.backToLocal)
  const switching = pending || pendingId !== null
  const local = activeId === null && !remoteId
  const activeMachine = machines.find(machine => machine.id === activeId)
  const Icon = activeMachine ? Server : remoteId ? Globe : House
  const activeColor = activeMachine?.color
  const view = remoteViewOf(remote)
  useWatch([view.url, view.tint], () => onChange(view.url, view.tint), { immediate: true })

  const [openingId, setOpeningId] = useState<string | null>(null)

  function handleOpenWindowError(err: unknown) {
    toast(t('remote.open_window_failed'), {})
    console.warn('[remote] open window failed:', err)
  }

  /** 未连接的机器先等连接成功，避免新窗口开出来再自己连、整页刷新一次 */
  async function openMachineWindow(machine: (typeof machines)[number]): Promise<void> {
    if (openingId !== null)
      return
    setOpeningId(machine.id)
    try {
      if (!(machine.state === 'connected' && machine.tunnelBaseUrl !== undefined)) {
        const ready = await remote.ensureConnected(machine.id)
        if (!ready) {
          toast(t('remote.connect_failed'), {})
          return
        }
      }
      await invoke('remote_open_window', { machineId: machine.id })
    }
    catch (err) {
      handleOpenWindowError(err)
    }
    finally {
      setOpeningId(null)
    }
  }

  if (!visible || (!enabled && !devices.length && !remoteId && !pending))
    return null

  return (
    <>
      <ConnectDialog remote={remote} />
      <If cond={pending}>
        <div className="pointer-events-auto fixed inset-x-0 top-11 bottom-0 z-10">
          <Loadable subtitle={t('remote.loading')} />
        </div>
      </If>
      <Dropdown onOpenChange={onOpenChange}>
        <Button
          className="h-7 text-[12.5px] px-1.5 ml-1 gap-1.5"
          size="sm"
          variant="ghost"
          aria-label={t('remote.switcher')}
        >
          <Icon className={cn(!device && !available && 'text-warning')} />
          <span className="max-w-28 truncate">{activeMachine?.name ?? device?.name ?? (remoteId ? 'Remote' : t('remote.local'))}</span>
          <If cond={activeColor !== undefined}>
            <span
              aria-hidden="true"
              className="size-1.5 rounded-full"
              style={activeColor !== undefined ? { backgroundColor: activeColor } : undefined}
            />
          </If>
        </Button>
        <Dropdown.Popover className="w-72!">
          <Dropdown.Menu>
            <If cond={!available}>
              <Dropdown.Item id="remote-degraded" isDisabled textValue={t('remote.degraded')}>
                <Description className="text-warning">{t('remote.degraded')}</Description>
              </Dropdown.Item>
            </If>
            <Dropdown.Section aria-label={t('remote.section_local')}>
              <Dropdown.Item
                id="remote-local"
                textValue={t('remote.local')}
                isDisabled={pending}
                onAction={() => select(null)}
              >
                <span className="flex w-full items-center gap-2">
                  <span
                    aria-hidden="true"
                    className={cn('size-1.5 rounded-full', local ? 'bg-success' : 'bg-line-strong')}
                  />
                  <House className="size-3.5 text-muted" />
                  <Label>{t('remote.local')}</Label>
                  <If cond={local}>
                    <Description className="ml-auto">{t('remote.current')}</Description>
                  </If>
                </span>
              </Dropdown.Item>
            </Dropdown.Section>
            <Dropdown.Section aria-label={t('remote.section_machines')}>
              <If cond={machines.length === 0 && devices.length === 0}>
                <Dropdown.Item id="remote-empty" isDisabled textValue={t('remote.empty')}>
                  <Description>{t('remote.empty')}</Description>
                </Dropdown.Item>
              </If>
              {devices.map(item => (
                <Dropdown.Item
                  key={item.id}
                  id={`device-${item.id}`}
                  textValue={item.name}
                  isDisabled={switching}
                  onAction={() => select(item.id)}
                >
                  <span className="flex w-full items-center gap-2">
                    <span aria-hidden="true" className={cn('size-1.5 shrink-0 rounded-full', item.online ? 'bg-success' : 'bg-line-strong')} />
                    <Globe className="size-3.5 shrink-0 text-muted" />
                    <Label className="truncate">{item.name}</Label>
                    <WindowActions
                      current={device?.id === item.id}
                      opening={createWindow.isPending && createWindow.variables === item.id}
                      disabled={switching || createWindow.isPending}
                      onOpen={() => createWindow.mutate(item.id)}
                    />
                  </span>
                </Dropdown.Item>
              ))}
              {machines.map((machine) => {
                const connected = machine.state === 'connected' && machine.tunnelBaseUrl !== undefined
                const subtitle = remoteMachineSubtitleOf(machine)
                return (
                  <Dropdown.Item
                    key={machine.id}
                    id={`remote-${machine.id}`}
                    textValue={machine.name}
                    isDisabled={switching || !available}
                    onAction={() => remote.switchTo(machine.id)}
                  >
                    <span
                      title={subtitle ?? machine.lastError}
                      className={cn(
                        'flex w-full items-center gap-2',
                        connected ? '' : 'opacity-60',
                      )}
                    >
                      <span
                        aria-hidden="true"
                        className={cn('size-1.5 shrink-0 rounded-full', machine.id === activeId ? 'bg-success' : dotClassOf(machine))}
                        style={machine.id !== activeId && machine.color !== undefined ? { backgroundColor: machine.color } : undefined}
                      />
                      <Server className="size-3.5 shrink-0 text-muted" />
                      <Label className="truncate">{machine.name}</Label>
                      <WindowActions
                        current={machine.id === activeId}
                        opening={openingId === machine.id}
                        disabled={switching || !available || openingId !== null}
                        onOpen={() => void openMachineWindow(machine)}
                      />
                    </span>
                  </Dropdown.Item>
                )
              })}
            </Dropdown.Section>
            <Dropdown.Section aria-label={t('remote.section_actions')}>
              {/* 活动远端连接的一键断开（视图先回本地，再向引擎发断开） */}
              <If cond={activeId !== null}>
                <Dropdown.Item
                  id="remote-disconnect-active"
                  textValue={t('remote.disconnect_active')}
                  onAction={() => {
                    if (activeId !== null)
                      void remote.disconnect(activeId)
                  }}
                >
                  <span className="flex w-full items-center gap-2 text-warning">
                    <Power className="size-3.5" />
                    <Label className="text-warning">{t('remote.disconnect_active')}</Label>
                  </span>
                </Dropdown.Item>
              </If>
              <Dropdown.Item
                id="remote-manage"
                isDisabled={onManage == null}
                textValue={t('remote.manage')}
                onAction={onManage}
              >
                <span className="flex w-full items-center gap-2">
                  <Gear className="size-3.5 text-muted" />
                  <Label>{t('remote.manage')}</Label>
                </span>
              </Dropdown.Item>
              <Dropdown.Item
                id="remote-sync"
                isDisabled={onSync == null}
                textValue={t('remote.sync')}
                onAction={onSync}
              >
                <span className="flex w-full items-center gap-2">
                  <ArrowUpToLine className="size-3.5 text-muted" />
                  <Label>{t('remote.sync')}</Label>
                </span>
              </Dropdown.Item>
            </Dropdown.Section>
          </Dropdown.Menu>
        </Dropdown.Popover>
      </Dropdown>
    </>
  )
}
