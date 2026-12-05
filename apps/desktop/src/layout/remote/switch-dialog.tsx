import type { Remote } from '@/hooks/use-remote'
import { Button, Description, Modal } from '@heroui/react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { cn } from 'tailwind-variants'
import { dotClassOf } from '@/hooks/use-remote'

export interface RemoteSwitchDialogProps {
  remote: Remote
  open: boolean
  onClose: () => void
  onManage: () => void
  onSync: () => void
}

/** macOS 无壳层导航栏时的当前窗口切换入口；与导航栏下拉的切换能力一致。 */
export function RemoteSwitchDialog({ remote, open, onClose, onManage, onSync }: RemoteSwitchDialogProps) {
  const { t } = useTranslation()
  const { machines, activeId, available, pendingId } = remote
  const activeMachine = machines.find(machine => machine.id === activeId)

  return (
    <Modal
      isOpen={open}
      onOpenChange={(next: boolean) => {
        if (!next)
          onClose()
      }}
    >
      <Modal.Backdrop>
        <Modal.Container size="sm">
          <Modal.Dialog>
            <Modal.CloseTrigger />
            <Modal.Header className="mb-2">
              <Modal.Heading>{t('remote.switch_title')}</Modal.Heading>
            </Modal.Header>
            <Modal.Body className="space-y-0.5">
              <button
                type="button"
                className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm hover:bg-panel2"
                onClick={() => {
                  remote.backToLocal()
                  onClose()
                }}
              >
                <span className={cn('size-1.5 rounded-full', activeMachine === undefined ? 'bg-success' : 'bg-line-strong')} />
                <span className="min-w-0 flex-1 truncate">{t('remote.local')}</span>
                <If cond={activeId === null}>
                  <Description>{t('remote.current')}</Description>
                </If>
              </button>

              <If cond={machines.length === 0}>
                <Description className="px-2 py-2">{t('remote.empty')}</Description>
              </If>

              {machines.map(machine => (
                <button
                  key={machine.id}
                  type="button"
                  disabled={!available || pendingId !== null}
                  className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm hover:bg-panel2 disabled:opacity-50"
                  onClick={() => {
                    remote.switchTo(machine.id)
                    onClose()
                  }}
                >
                  <span
                    className={cn('size-1.5 shrink-0 rounded-full', machine.id === activeId ? 'bg-success' : dotClassOf(machine))}
                    style={machine.id !== activeId && machine.color !== undefined ? { backgroundColor: machine.color } : undefined}
                  />
                  <span className="min-w-0 flex-1 truncate">{machine.name}</span>
                  <If cond={machine.id === activeId}>
                    <Description>{t('remote.current')}</Description>
                  </If>
                </button>
              ))}
            </Modal.Body>
            <Modal.Footer>
              <If cond={activeId !== null}>
                <Button
                  variant="tertiary"
                  className="text-warning"
                  onPress={() => {
                    if (activeId !== null)
                      void remote.disconnect(activeId)
                    onClose()
                  }}
                >
                  {t('remote.disconnect_active')}
                </Button>
              </If>
              <Button
                variant="tertiary"
                onPress={() => {
                  onManage()
                  onClose()
                }}
              >
                {t('remote.manage')}
              </Button>
              <Button
                variant="tertiary"
                onPress={() => {
                  onSync()
                  onClose()
                }}
              >
                {t('remote.sync')}
              </Button>
            </Modal.Footer>
          </Modal.Dialog>
        </Modal.Container>
      </Modal.Backdrop>
    </Modal>
  )
}
