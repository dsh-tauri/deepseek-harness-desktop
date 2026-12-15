import type { InternalPluginPhaseDetail, InternalPluginsPhasePayload } from './types'
import { describe, expect, it } from 'vitest'
import english from '@/i18n/locales/en-US.json'
import { internalPluginReason } from './utils'

function translate(key: string) {
  return english[key as keyof typeof english]
}

function payload(detail: InternalPluginPhaseDetail): InternalPluginsPhasePayload {
  return { phase: 'progress', detail, completed: 1, total: 3, entry: 'dsh-tauri' }
}

describe('internalPluginReason', () => {
  it('检查与安装共用固定提示，心跳不追加数量和插件名，完成后清空', () => {
    const checking = internalPluginReason(payload('checking'), '', translate)
    const installing = internalPluginReason(payload('installing'), checking, translate)
    expect(checking).toBe('Installing internal plugins…')
    expect(installing).toBe(checking)
    expect(internalPluginReason(payload('heartbeat'), installing, translate)).toBe(installing)
    expect(internalPluginReason({ ...payload('done'), phase: 'done' }, installing, translate)).toBe('')
  })

  it('保留等待、超时和取消提示', () => {
    expect(internalPluginReason(payload('waiting'), '', translate)).toBe(english['status.internal_waiting'])
    expect(internalPluginReason(payload('timeout'), '', translate)).toBe(english['status.internal_timeout'])
    expect(internalPluginReason(payload('cancelled'), '', translate)).toBe(english['status.internal_cancelled'])
  })
})
