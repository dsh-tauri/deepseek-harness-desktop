import type { IconComponent } from './loadable'
import type { SetupStatus } from '@/store/modules/harness'
import { ArrowRightFromSquare, CircleCheck, CircleExclamation, CircleInfo, Copy, Magnifier, Rocket } from '@gravity-ui/icons'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If, Then } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { button } from '@/components/primitives'
import { store } from '@/store'
import { containsPatchEntryUnresolved } from '@/store/modules/harness'
import { writeClipboardText } from '@/utils/clipboard'
import { toast } from '@/utils/toast'
import { Loadable } from './loadable'

// 各阶段对应不同图标，保持与 logo 一致的黑白中性色调
const STATUS_ICONS: Record<SetupStatus, IconComponent> = {
  checking: Magnifier,
  installing: ArrowRightFromSquare,
  starting: Rocket,
  preinstall: CircleInfo,
  ready: CircleCheck,
  error: CircleExclamation,
}

async function copyLogsHandler(t: (key: string) => string) {
  let logs: string
  try {
    logs = await invoke<string>('read_run_logs')
  }
  catch (err) {
    // 读取失败必须可见：静默 catch 会让「复制日志」看起来毫无反应
    console.error('[Setup] failed to read logs:', err)
    toast(t('messages.logs_read_failed'), { variant: 'danger' })
    return
  }
  // 成功/失败提示由 writeClipboardText 统一给出，这里只记录日志
  await writeClipboardText(logs, t('messages.logs_copied')).catch((err) => {
    console.error('[Setup] failed to copy logs:', err)
  })
}

/**
 * 安装/更新页：基于通用 Loadable 组件渲染，
 * 视觉与官方 web shell 的 boot 加载页（AppRoot）一致。
 * 状态与重试动作直接从 harness store 读取，不再接收 props。
 */
export function Setup() {
  const { t } = useTranslation()
  const {
    status,
    installer,
    errorMsg,
    errorLogs,
    pluginConflictHint,
    inotifyLimitHint,
    patchLayerHint,
    heapOomHint,
  } = useStore(store.harness)
  const error = status === 'error'
  const installing = status === 'installing'
  const heading = error ? t('status.error') : (installer.title || t('status.installing'))
  const StatusIcon = STATUS_ICONS[status]
  // 安装中展示安装日志；错误态展示启动失败时从 dsh 服务日志读取的真实错误行。
  const logs = installing ? installer.logs : (error && errorLogs.length > 0 ? errorLogs : undefined)
  const hint = error ? (patchLayerHint || pluginConflictHint || inotifyLimitHint || heapOomHint) : undefined
  // 补丁层问题分两种，恢复动作不同：语法错误整层隔离（改名备份），悬空 insert 只
  // 剥离解析不到的条目。两者的提示共用 patchLayerHint，入口按错误特征二选一。
  const patchEntriesUnresolved = error && containsPatchEntryUnresolved(errorMsg)
  const patchLayerBroken = error && patchLayerHint !== '' && !patchEntriesUnresolved

  const { core_npm_registry: npmRegistry, core_asar: coreAsar } = useStore(store.setting)
  const [savingSource, setSavingSource] = useState(false)
  const sourceValue = coreAsar ? 'pkg' : (npmRegistry ?? 'auto')
  const sourceOptions = [
    { value: 'pkg', label: t('setup.core_source_pkg') },
    { value: 'auto', label: t('setup.npm_registry_auto') },
    { value: 'https://registry.npmmirror.com/', label: t('setup.npm_registry_npmmirror') },
    { value: 'https://registry.npmjs.org/', label: t('setup.npm_registry_npmjs') },
  ]
  if (!coreAsar && npmRegistry && !sourceOptions.some(item => item.value === npmRegistry))
    sourceOptions.splice(1, 0, { value: npmRegistry, label: npmRegistry })

  async function changeSource(value: string) {
    if (savingSource || value === sourceValue)
      return
    setSavingSource(true)
    try {
      if (value === 'pkg') {
        await invoke('set_core_asar', { enabled: true })
      }
      else {
        await store.setting.update({ coreNpmRegistry: value === 'auto' ? '' : value })
        await invoke('set_core_asar', { enabled: false })
      }
      await store.setting.refresh()
      toast(t('setup.core_source_saved'), { timeout: 3000 })
    }
    catch (err) {
      console.error('[Setup] failed to switch core download source:', err)
      toast(t('setup.core_source_save_failed'), { variant: 'danger', description: String(err) })
    }
    finally {
      setSavingSource(false)
    }
  }

  return (
    <Loadable
      icon={StatusIcon}
      title={heading}
      subtitle={error ? undefined : installer.detail || t('status.installing')}
      percentage={installing ? installer.percentage : undefined}
      logs={logs}
      errorMsg={error ? errorMsg : undefined}
      testId={error ? 'dsh-setup-error' : undefined}
    >
      {hint && (
        <p className="m-0 text-xs leading-[18px] break-all text-load-muted">{hint}</p>
      )}
      <If cond={installing || error}>
        <div className="flex flex-col items-center gap-1">
          <label className="flex items-center gap-2 text-xs text-load-muted">
            <span>{t('setup.core_source')}</span>
            <select
              className="h-7 rounded-md border border-line/40 bg-transparent px-2 text-xs text-load-ink"
              value={sourceValue}
              disabled={savingSource}
              aria-label={t('setup.core_source')}
              data-testid="dsh-setup-npm-registry"
              onChange={event => void changeSource(event.target.value)}
            >
              {sourceOptions.map(item => (
                <option key={item.value || 'auto'} value={item.value}>{item.label}</option>
              ))}
            </select>
          </label>
          <p className="m-0 max-w-[360px] text-[11px] leading-4 text-load-muted">{t('setup.core_source_hint')}</p>
        </div>
      </If>
      <If cond={error}>
        <Then>
          {/* 错误态操作区：复制日志 / 重试 / 补丁层恢复入口放同一行，避免叠罗汉 */}
          <div className="flex flex-wrap items-center justify-center gap-2">
            <button
              className={button({ tone: 'ghost', size: 'sm' })}
              onClick={() => copyLogsHandler(t)}
            >
              <Copy className="size-4" />
              {t('buttons.copy_logs')}
            </button>
            <button
              className={button({ tone: 'primary', size: 'sm' })}
              onClick={() => {
                void store.harness.boot()
              }}
            >
              {t('app.retry')}
            </button>
            <If cond={patchLayerBroken}>
              <button
                className={button({ tone: 'primary', size: 'sm' })}
                onClick={() => {
                  void store.harness.quarantineBrokenPatchLayers()
                }}
              >
                {t('buttons.quarantine_patch')}
              </button>
            </If>
            <If cond={patchEntriesUnresolved}>
              <button
                className={button({ tone: 'primary', size: 'sm' })}
                onClick={() => {
                  void store.harness.stripUnresolvedPatchEntries()
                }}
              >
                {t('buttons.strip_patch_entries')}
              </button>
            </If>
          </div>
        </Then>
      </If>
    </Loadable>
  )
}
