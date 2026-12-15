import { CircleExclamation } from '@gravity-ui/icons'
import { Button, Chip, Description, Spinner } from '@heroui/react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { store } from '@/store'

/** 失败原因 → i18n 键映射（title / detail，detail 用 {{detail}} 插值） */
const REASON_KEYS: Record<string, { title: string, detail: string }> = {
  duplicate_route: { title: 'recovery.reason.duplicate_route.title', detail: 'recovery.reason.duplicate_route.detail' },
  duplicate_loader_entry: { title: 'recovery.reason.duplicate_loader_entry.title', detail: 'recovery.reason.duplicate_loader_entry.detail' },
  cannot_resolve_bundle: { title: 'recovery.reason.cannot_resolve_bundle.title', detail: 'recovery.reason.cannot_resolve_bundle.detail' },
  no_dsh_bundle: { title: 'recovery.reason.no_dsh_bundle.title', detail: 'recovery.reason.no_dsh_bundle.detail' },
  slot_conflict: { title: 'recovery.reason.slot_conflict.title', detail: 'recovery.reason.slot_conflict.detail' },
  version_incompatible: { title: 'recovery.reason.version_incompatible.title', detail: 'recovery.reason.version_incompatible.detail' },
  load_failed: { title: 'recovery.reason.load_failed.title', detail: 'recovery.reason.load_failed.detail' },
  runtime: { title: 'recovery.reason.runtime.title', detail: 'recovery.reason.runtime.detail' },
  unknown: { title: 'recovery.reason.unknown.title', detail: 'recovery.reason.unknown.detail' },
}

export function Recovery({ fullScreen = false }: { fullScreen?: boolean }) {
  const { t } = useTranslation()
  const { recovery, exhausted } = useStore(store.recovery)

  if (!recovery.required || !recovery.info) {
    return null
  }

  const info = recovery.info
  const multiple = info.plugins.length > 1
  const reasonKeys = REASON_KEYS[info.reason] ?? REASON_KEYS.unknown
  const heading = multiple
    ? t('recovery.heading_many', { count: info.plugins.length })
    : t('recovery.heading_one')
  const removeLabel = multiple
    ? t('recovery.remove_many', { count: info.plugins.length })
    : t('recovery.remove_one')
  const reasonDetail = info.detail
    ? t(reasonKeys.detail, { detail: info.detail })
    : t(reasonKeys.detail)
  const busy = fullScreen && Boolean(recovery.busy)
  const upgrading = recovery.busy === 'upgrade'
  const removing = recovery.busy === 'remove'
  const unavailable = recovery.upgradeError?.match(/^NO_COMPATIBLE_PLUGIN_UPGRADE: (.+)$/)?.[1]
  const upgradeFailure = unavailable
    ? t('recovery.upgrade_unavailable', { name: unavailable })
    : t('recovery.upgrade_failed', { detail: recovery.upgradeError ?? '' })

  return (
    <div
      className={fullScreen
        ? 'flex h-full w-full items-center justify-center overflow-auto bg-startup p-6'
        : 'fixed inset-0 z-50 flex items-center justify-center bg-backdrop p-4'}
    >
      <div className={`w-full ${fullScreen ? 'max-w-[640px]' : 'max-w-[560px]'}`}>
        {/* 运行期弹窗必须是**不透明**面板：`bg-panel2/40` 只有 40% 不透明度，页面内容会直接
            透出来（表现为「弹窗透明、与页面内容重叠」）；全屏恢复页底下是与 navbar 同 alpha
            的启动底色，半透明面板才是想要的层次感，故只在非 fullScreen 分支换成实心 `bg-panel`。 */}
        <div className={fullScreen
          ? 'rounded-xl border border-line bg-panel2/40 p-6'
          : 'rounded-xl border border-line bg-panel p-6 shadow-lg'}
        >
          <div className="mb-4 flex items-center gap-3">
            <div className="flex size-12 shrink-0 items-center justify-center rounded-full bg-danger/10 text-danger">
              <CircleExclamation className="size-6" />
            </div>
            <div className="min-w-0">
              <p className="m-0 text-base font-semibold text-ink">{heading}</p>
              <p className="m-0 text-xs text-muted">{t(reasonKeys.title)}</p>
            </div>
          </div>

          <Description className="mb-3 text-sm text-ink">
            {reasonDetail}
          </Description>

          <div className="mb-3 space-y-1.5">
            {info.plugins.map(pkg => (
              <div key={pkg} className="flex items-center justify-between gap-2 rounded-md bg-black/5 px-3 py-2">
                <code className="min-w-0 truncate font-mono text-sm text-ink">{pkg}</code>
                <Chip className="shrink-0 text-xs" variant="primary" color="danger" size="sm">
                  {t('recovery.offender')}
                </Chip>
              </div>
            ))}
          </div>

          <If cond={exhausted}>
            <p className="m-0 mb-3 text-xs text-warning">{t('recovery.summary_exhausted')}</p>
          </If>

          <p className="m-0 mb-4 text-xs text-load-muted">{t('recovery.safety_note')}</p>

          {/* 错误信息默认展示（含原始错误，便于排查） */}
          <div className="mb-4 max-h-48 overflow-auto rounded-md bg-black/5 p-3">
            <pre className="m-0 whitespace-pre-wrap break-all font-mono text-[11px] text-muted">
              {info.rawError || '—'}
            </pre>
          </div>

          <If cond={fullScreen}>
            <If cond={recovery.upgradeError !== undefined} else={<p className="mb-3 text-xs text-muted">{t('recovery.upgrade_hint')}</p>}>
              <p role="alert" className="mb-3 max-h-24 overflow-auto break-words text-sm text-danger">{upgradeFailure}</p>
            </If>
          </If>
          <div className="flex flex-wrap items-center gap-2">
            <If cond={fullScreen}>
              <Button variant="primary" isDisabled={busy} onPress={() => store.recovery.recoverAndRedetect('upgrade')}>
                <If cond={upgrading} then={<Spinner size="sm" color="current" />} />
                {upgrading ? t('recovery.upgrading') : t('recovery.upgrade')}
              </Button>
            </If>
            <Button
              variant={fullScreen ? 'danger-soft' : 'danger'}
              isDisabled={busy}
              onPress={() => store.recovery.recoverAndRedetect('remove')}
            >
              <span className="flex items-center gap-1">
                <If cond={removing} then={<Spinner size="sm" color="current" />} />
                {removing ? t('recovery.removing') : removeLabel}
              </span>
            </Button>
            <Button variant="tertiary" isDisabled={busy} onPress={() => store.harness.restart()}>
              {t('recovery.restart')}
            </Button>
            <Button variant="ghost" isDisabled={busy} onPress={() => store.recovery.dismissRecovery()}>
              {t('recovery.dismiss')}
            </Button>
          </div>
        </div>
      </div>
    </div>
  )
}
