import type { RuntimeInfo } from '@/types'
import { ChevronRight, Copy } from '@gravity-ui/icons'
import { Button, Link, Spinner } from '@heroui/react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { Info } from '@/components/info'
import { Panel } from '@/components/panel'
import { queryKeys } from '@/config/query-keys'
import { store } from '@/store'
import { writeClipboardText } from '@/utils/clipboard'

/** 「运行配置」面板：环境信息只在报障时才会看，从「应用」面板独立成项。 */
export function ConfigRuntime() {
  const { t } = useTranslation()
  const { updateInfo } = useStore(store.harnessUpdater)

  // 1. 数据查询 (Queries)
  const { data: info } = useQuery({
    queryKey: queryKeys.info,
    queryFn: () => invoke<RuntimeInfo>('get_runtime_info'),
  })

  // 5. 使用 useMutation 封装复制环境信息流程
  const { mutate: onCopyEnvironment, isPending: copyingEnvironment } = useMutation({
    mutationFn: async () => {
      if (!info)
        return
      await writeClipboardText([
        `${t('ui.current_version')}: ${info.app_version}`,
        `${t('ui.dsh_version')}: ${info.dsh_version ?? '-'}`,
        `${t('ui.node_version')}: ${info.node_version ? `v${info.node_version}` : '-'}`,
        `${t('ui.platform')}: ${info.platform} / ${info.arch}`,
      ].join('\n'), t('messages.environment_copied'))
    },
    onError: (err: unknown) => {
      console.error('[ConfigRuntime] copy environment info failed:', err)
    },
  })

  function handleShowNewVersion() {
    store.harnessUpdater.showToast(() => store.harnessUpdater.handleUpdate())
  }

  return (
    <div className="space-y-3">
      <Panel.Header title={t('config.runtime')} testId="dsh-config-panel-title" />
      <div className="space-y-2" data-testid="dsh-config-environment">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-semibold uppercase tracking-wider text-muted">
            {t('config.runtime.environment')}
          </span>
          <Button
            size="sm"
            variant="tertiary"
            isDisabled={!info || copyingEnvironment}
            onPress={() => onCopyEnvironment()}
            data-testid="dsh-config-copy-environment"
          >
            <If cond={copyingEnvironment} then={<Spinner size="sm" color="current" />} else={<Copy className="size-3.5" />} />
            {t('buttons.copy_environment')}
          </Button>
        </div>
        <div className="space-y-1">
          <Info term={t('ui.current_version')}>{info?.app_version ?? '-'}</Info>
          <Info term={t('ui.dsh_version')}>
            <span>{info?.dsh_version ?? '-'}</span>
            <If cond={updateInfo}>
              <Link className="ml-2 text-[10px] text-info" onClick={handleShowNewVersion}>
                {t('menu.new_version')}
                <ChevronRight className="scale-75" />
              </Link>
            </If>
          </Info>
          <Info term={t('ui.node_version')}>{info?.node_version ? `v${info.node_version}` : '-'}</Info>
          <Info term={t('ui.platform')}>
            {info ? `${info.platform} / ${info.arch}` : '-'}
          </Info>
        </div>
      </div>
    </div>
  )
}
