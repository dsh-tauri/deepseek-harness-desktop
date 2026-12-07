import type { CSSProperties, ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import type { MachineRow, SecretValues } from '../types/index'
import { Button, ChevronDown, ChevronRight, Field, Icon, Input, Modal, Switch, Text } from 'dsh-tauri-ui/client'
import { cn } from 'dsh-tauri/client'
import { useState } from 'react'
import { DEFAULT_REMOTE_PORT, DEFAULT_SSH_PORT } from '../../shared/constants'

const COLOR_CHOICES = [
  '#4176E6',
  '#0EA5E9',
  '#14B8A6',
  '#22C55E',
  '#F59E0B',
  '#F97316',
  '#EF4444',
  '#A855F7',
]

const ID_PATTERN = /^[a-z0-9][a-z0-9-]*$/u

export interface MachineFormModalProps {
  mode: 'add' | 'edit'
  initial?: MachineRow
  takenIds: ReadonlySet<string>
  saving: boolean
  t: (key: RemoteKey) => string
  onSubmit: (row: MachineRow, secrets: SecretValues) => void
  onClose: () => void
}

function slugOf(host: string): string {
  return host
    .trim()
    .toLowerCase()
    .replace(/^.*@/u, '')
    .replace(/[^a-z0-9-]+/gu, '-')
    .replace(/^-+|-+$/gu, '')
}

function freeIdOf(base: string, taken: ReadonlySet<string>): string {
  if (!taken.has(base))
    return base
  for (let index = 2; ; index += 1) {
    const candidate = `${base}-${index}`
    if (!taken.has(candidate))
      return candidate
  }
}

function numberOf(raw: string, fallback: number): number {
  const parsed = Number(raw)
  return raw !== '' && Number.isFinite(parsed) ? parsed : fallback
}

function hasCustomAdvanced(row: MachineRow | undefined): boolean {
  if (row === undefined)
    return false
  return row.remotePort !== DEFAULT_REMOTE_PORT
    || (row.profileName !== undefined && row.profileName !== '' && row.profileName !== 'remote')
    || (row.startCommand !== undefined && row.startCommand !== '')
}

export function MachineFormModal({ mode, initial, takenIds, saving, t, onSubmit, onClose }: MachineFormModalProps): ReactNode {
  const [host, setHost] = useState(initial?.host ?? '')
  const [port, setPort] = useState(String(initial?.port ?? DEFAULT_SSH_PORT))
  const [name, setName] = useState(initial?.name ?? '')
  const [user, setUser] = useState(initial?.user ?? '')
  const [password, setPassword] = useState('')
  const [passphrase, setPassphrase] = useState('')
  const [color, setColor] = useState(initial?.color ?? '')
  const [tintBorder, setTintBorder] = useState(initial?.tintBorder === true)
  const [remotePort, setRemotePort] = useState(String(initial?.remotePort ?? DEFAULT_REMOTE_PORT))
  const [profileName, setProfileName] = useState(initial?.profileName ?? '')
  const [startCommand, setStartCommand] = useState(initial?.startCommand ?? '')
  const [advancedOpen, setAdvancedOpen] = useState(() => mode === 'edit' && hasCustomAdvanced(initial))
  const [touched, setTouched] = useState(false)

  const trimmedHost = host.trim()
  const trimmedName = name.trim()
  const slug = slugOf(host)
  const effectiveId = mode === 'edit'
    ? (initial?.id ?? '')
    : (slug === '' ? '' : freeIdOf(slug, takenIds))

  const errorKey: RemoteKey | null
    = trimmedHost === ''
      ? 'form.hostRequired'
      : mode === 'edit' && trimmedName === ''
        ? 'form.nameRequired'
        : mode === 'add' && !ID_PATTERN.test(effectiveId)
          ? 'form.idInvalid'
          : mode === 'add' && takenIds.has(effectiveId)
            ? 'form.idTaken'
            : null

  const activeColor = color === '' ? undefined : color
  const hasStartCommand = startCommand.trim() !== ''

  function submit(): void {
    setTouched(true)
    if (errorKey !== null || saving)
      return
    const trimmedProfile = profileName.trim()
    const trimmedCommand = startCommand.trim()
    const row: MachineRow = {
      id: effectiveId,
      name: trimmedName === '' ? effectiveId : trimmedName,
      host: trimmedHost,
      port: numberOf(port, DEFAULT_SSH_PORT),
      user: user.trim(),
      hasPassword: initial?.hasPassword === true,
      hasPassphrase: initial?.hasPassphrase === true,
      remotePort: numberOf(remotePort, DEFAULT_REMOTE_PORT),
      ...trimmedProfile === '' ? {} : { profileName: trimmedProfile },
      ...trimmedCommand === '' ? {} : { startCommand: trimmedCommand },
      ...activeColor === undefined ? {} : { color: activeColor },
      ...activeColor !== undefined && tintBorder ? { tintBorder: true } : {},
    }
    const secrets: SecretValues = {
      ...password === '' ? {} : { password },
      ...passphrase === '' ? {} : { passphrase },
    }
    onSubmit(row, secrets)
  }

  return (
    <Modal
      open
      onClose={onClose}
      title={t(mode === 'edit' ? 'form.editTitle' : 'form.addTitle')}
      closeLabel={t('cancel')}
      className="w-[min(560px,100%)]!"
      contentClassName="max-h-[calc(100vh-160px)]! overflow-y-auto"
      footer={(
        <>
          <Button variant="ghost" disabled={saving} onClick={onClose}>{t('cancel')}</Button>
          <Button variant="primary" disabled={saving || errorKey !== null} data-testid="machine-form-submit" onClick={submit}>
            {t('save')}
          </Button>
        </>
      )}
    >
      <div className="flex flex-col gap-[16px]" data-testid={mode === 'edit' ? `editor-${effectiveId}` : 'machine-form-add'}>
        <div className="flex flex-col gap-[12px]">
          <div className="grid grid-cols-[minmax(0,1fr)_104px] gap-[12px] max-[480px]:grid-cols-1">
            <Field label={t('form.host')}>
              <Input
                className="box-border w-full"
                value={host}
                placeholder={t('form.hostPlaceholder')}
                autoFocus
                disabled={saving}
                onChange={(event) => {
                  setTouched(true)
                  setHost(event.target.value)
                }}
              />
            </Field>
            <Field label={t('form.port')}>
              <Input
                className="box-border w-full"
                type="number"
                value={port}
                disabled={saving}
                onChange={event => setPort(event.target.value)}
              />
            </Field>
          </div>
          <div className="grid grid-cols-2 gap-[12px] max-[480px]:grid-cols-1">
            <Field label={t('form.name')}>
              <Input
                className="box-border w-full"
                value={name}
                placeholder={effectiveId === '' ? t('form.namePlaceholder') : effectiveId}
                disabled={saving}
                onChange={(event) => {
                  setTouched(true)
                  setName(event.target.value)
                }}
              />
            </Field>
            <Field label={t('form.user')}>
              <Input
                className="box-border w-full"
                value={user}
                placeholder={t('form.userPlaceholder')}
                disabled={saving}
                onChange={event => setUser(event.target.value)}
              />
            </Field>
          </div>
        </div>

        <div className="flex flex-col gap-[10px] border-t border-border-l2 pt-[14px]">
          <span className="text-[12px] leading-[18px] font-medium text-secondary">{t('form.sectionAuth')}</span>
          <div className="grid grid-cols-2 gap-[12px] max-[480px]:grid-cols-1">
            <Field label={t('form.password')}>
              <Input
                className="box-border w-full"
                type="password"
                value={password}
                placeholder={initial?.hasPassword === true ? t('form.secretSet') : t('form.secretUnset')}
                disabled={saving}
                onChange={event => setPassword(event.target.value)}
              />
            </Field>
            <Field label={t('form.passphrase')}>
              <Input
                className="box-border w-full"
                type="password"
                value={passphrase}
                placeholder={initial?.hasPassphrase === true ? t('form.secretSet') : t('form.secretUnset')}
                disabled={saving}
                onChange={event => setPassphrase(event.target.value)}
              />
            </Field>
          </div>
        </div>

        <div className="flex flex-col gap-[10px] border-t border-border-l2 pt-[14px]">
          <span className="text-[12px] leading-[18px] font-medium text-secondary">{t('form.sectionAppearance')}</span>
          <div className="flex flex-wrap items-center justify-between gap-[12px]">
            <div className="inline-flex flex-wrap items-center gap-[8px]" role="group" aria-label={t('form.color')}>
              {COLOR_CHOICES.map(choice => (
                <button
                  key={choice}
                  type="button"
                  className={cn(
                    'box-border h-[20px] w-[20px] cursor-pointer rounded-full border border-border-l2 bg-[color:var(--swatch-color)] p-0 hover:border-border-l4',
                    activeColor === choice && 'outline-2 outline-brand outline-offset-2',
                  )}
                  data-selected={activeColor === choice}
                  style={{ '--swatch-color': choice } as CSSProperties}
                  aria-label={`${t('form.color')}: ${choice}`}
                  aria-pressed={activeColor === choice}
                  disabled={saving}
                  onClick={() => {
                    if (activeColor === choice) {
                      setColor('')
                      setTintBorder(false)
                    }
                    else {
                      setColor(choice)
                    }
                  }}
                />
              ))}
              <button
                type="button"
                className={cn(
                  'box-border h-[20px] w-[20px] cursor-pointer rounded-full border border-border-l2 bg-[image:linear-gradient(to_top_right,transparent_calc(50%_-_1px),var(--dsw-alias-label-tertiary),transparent_calc(50%_+_1px))] p-0 hover:border-border-l4',
                  activeColor === undefined && 'outline-2 outline-brand outline-offset-2',
                )}
                data-selected={activeColor === undefined}
                aria-label={t('form.colorNone')}
                aria-pressed={activeColor === undefined}
                title={t('form.colorNone')}
                disabled={saving}
                onClick={() => {
                  setColor('')
                  setTintBorder(false)
                }}
              />
            </div>
            <div className="inline-flex items-center gap-[8px]">
              <span className="text-[12px] leading-[18px] text-secondary">{t('form.tintBorder')}</span>
              <Switch
                checked={activeColor !== undefined && tintBorder}
                disabled={saving || activeColor === undefined}
                label={t('form.tintBorder')}
                onChange={setTintBorder}
              />
            </div>
          </div>
        </div>

        <div className="flex flex-col gap-[12px] border-t border-border-l2 pt-[14px]">
          <button
            type="button"
            className="flex w-full cursor-pointer items-center justify-between border-0 bg-transparent p-0 text-left [font-family:inherit] text-[12px] leading-[18px] font-medium text-secondary hover:text-primary"
            aria-expanded={advancedOpen}
            data-testid="machine-form-advanced-toggle"
            onClick={() => setAdvancedOpen(open => !open)}
          >
            <span>{t('form.sectionAdvanced')}</span>
            <Icon size={14} as={advancedOpen ? ChevronDown : ChevronRight} />
          </button>
          {advancedOpen
            ? (
                <div className="flex flex-col gap-[12px]" data-testid="machine-form-advanced">
                  <div className="grid grid-cols-2 gap-[12px] max-[480px]:grid-cols-1">
                    <Field label={t('form.remotePort')}>
                      <Input
                        className="box-border w-full"
                        type="number"
                        value={remotePort}
                        disabled={saving}
                        onChange={event => setRemotePort(event.target.value)}
                      />
                    </Field>
                    <Field label={t('form.profileName')}>
                      <Input
                        className="box-border w-full"
                        value={profileName}
                        placeholder="remote"
                        disabled={saving || hasStartCommand}
                        onChange={event => setProfileName(event.target.value)}
                      />
                    </Field>
                  </div>
                  <Field label={t('form.startCommand')}>
                    <Input
                      className="box-border w-full"
                      value={startCommand}
                      placeholder={t('form.startCommandPlaceholder')}
                      disabled={saving}
                      onChange={event => setStartCommand(event.target.value)}
                    />
                  </Field>
                </div>
              )
            : null}
        </div>

        {touched && errorKey !== null
          ? <Text tone="error" role="alert">{t(errorKey)}</Text>
          : null}
      </div>
    </Modal>
  )
}
