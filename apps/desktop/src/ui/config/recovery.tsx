import { Button, Chip } from '@heroui/react'
import { useMutation } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useStore } from 'valtio-define'
import { useDshPluginsManager } from '@/hooks/use-plugins-manager'
import { isRequiredSettingsUiMissing, readSettingsUiState } from '@/hooks/use-required-settings-ui'
import { store } from '@/store'
import { diagnosePlugins } from './recovery-model'

/** 「插件诊断与恢复」面板组件 */
export function ConfigRecovery() {
  const { t } = useTranslation()
  const manager = useDshPluginsManager()
  const diagnostics = useStore(store.pluginDiagnostics)
  const [selected, setSelected] = useState<string[]>([])

  useEffect(() => {
    store.pluginDiagnostics.request()
  }, [])

  const missingSettings = isRequiredSettingsUiMissing(readSettingsUiState())
  const diagnosis = diagnosePlugins(manager.installed, diagnostics.snapshot)
  const selectableIds = new Set(diagnosis.rows.filter(row => row.selectable).map(row => row.id))
  const chosen = selected.filter(id => selectableIds.has(id))
  const selectedSet = new Set(chosen)
  const runtimeUnavailable = diagnostics.snapshot === null && !diagnostics.pending

  const restore = useMutation({
    mutationFn: (ids: string[]) => manager.enable(ids),
    onSuccess: () => {
      setSelected([])
      store.pluginDiagnostics.request()
    },
    onError: (error) => {
      console.error('[ConfigRecovery] restore failed:', error)
    },
  })

  function toggle(id: string): void {
    setSelected(current => current.includes(id) ? current.filter(item => item !== id) : [...current, id])
  }

  const settingsStateKey = diagnosis.settings.state === 'loaded'
    ? 'recovery.settings_loaded'
    : diagnosis.settings.state === 'disabled'
      ? 'recovery.settings_disabled'
      : diagnosis.settings.state === 'missing'
        ? 'recovery.settings_missing'
        : 'recovery.settings_unknown'
  const settingsDetail = `${t('recovery.required_component')}：${t(settingsStateKey)}${diagnosis.settings.disabledBy.length > 0 ? `；${t('recovery.blocked_by', { names: diagnosis.settings.disabledBy.join(', ') })}` : ''}`

  return (
    <div data-testid="dsh-plugin-recovery" className="flex flex-col gap-4">
      <div>
        <h3 className="text-lg font-semibold text-ink">{t('recovery.title')}</h3>
        <p className="mt-1 text-sm text-muted">{t('recovery.description')}</p>
      </div>

      {missingSettings && (
        <div data-testid="dsh-recovery-missing-settings" className="rounded-md border border-warning/40 bg-warning/10 p-3 text-sm">
          <p className="font-medium">{t('recovery.missing_settings')}</p>
          <p className="mt-1 text-xs text-muted">
            {settingsDetail}
          </p>
        </div>
      )}

      <div className="flex items-center justify-between gap-3">
        <div className="text-xs text-muted" role="status">
          {diagnostics.pending
            ? t('recovery.refreshing')
            : runtimeUnavailable
              ? `${t('recovery.runtime_unavailable')}${diagnostics.error ? `（${diagnostics.error}）` : ''}`
              : t('recovery.hint')}
        </div>
        <Button
          size="sm"
          variant="ghost"
          isDisabled={diagnostics.pending || restore.isPending}
          onPress={() => { store.pluginDiagnostics.request() }}
          data-testid="dsh-recovery-refresh"
        >
          {t('recovery.refresh')}
        </Button>
      </div>

      {diagnosis.rows.length === 0
        ? <p data-testid="dsh-recovery-empty" className="text-sm text-muted">{t('recovery.empty')}</p>
        : (
            <ul className="flex flex-col divide-y divide-border-l2 rounded-md border border-border-l2">
              {diagnosis.rows.map((row) => {
                const checked = selectedSet.has(row.id)
                const mismatch = row.status === 'enabled-not-loaded' || row.status === 'disabled-but-loaded'
                return (
                  <li key={row.id} data-testid={`dsh-recovery-row-${row.id}`} className="flex items-start gap-3 p-3">
                    {row.selectable && (
                      <input
                        type="checkbox"
                        className="mt-1 size-4"
                        checked={checked}
                        disabled={restore.isPending}
                        aria-label={t('recovery.select', { name: row.name })}
                        data-testid={`dsh-recovery-select-${row.id}`}
                        onChange={() => { toggle(row.id) }}
                      />
                    )}
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-sm font-medium text-ink">{row.name}</span>
                        <span className="truncate text-xs text-muted">{row.id}</span>
                        <Chip size="sm" variant="soft" color={row.disabled ? 'default' : 'success'}>
                          {row.disabled ? t('recovery.record_disabled') : t('recovery.record_enabled')}
                        </Chip>
                        <Chip size="sm" variant="soft" color={row.actual === 'not-loaded' ? 'default' : row.actual === 'loaded' ? 'success' : 'default'}>
                          {row.actual === 'loaded'
                            ? t('recovery.actual_loaded')
                            : row.actual === 'not-loaded'
                              ? t('recovery.actual_not_loaded')
                              : t('recovery.actual_unknown')}
                        </Chip>
                        {mismatch && <Chip size="sm" variant="soft" color="danger">{t('recovery.mismatch')}</Chip>}
                      </div>
                      {row.diagnostics.length > 0 && (
                        <p className="mt-1 break-all text-xs text-danger">{row.diagnostics.join('；')}</p>
                      )}
                    </div>
                  </li>
                )
              })}
            </ul>
          )}

      <div className="flex items-center gap-3">
        <Button
          size="sm"
          variant="primary"
          isDisabled={chosen.length === 0 || restore.isPending}
          onPress={() => { restore.mutate(chosen) }}
          data-testid="dsh-recovery-restore"
        >
          {restore.isPending ? t('recovery.restoring') : t('recovery.restore', { count: chosen.length })}
        </Button>
        <span className="text-xs text-muted">{t('recovery.only_selected')}</span>
      </div>
    </div>
  )
}
