import type { PluginRecoveryInfo } from './types'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { defineStore } from 'valtio-define'
import { harness } from '../harness'
import { MAX_RECOVERY_ATTEMPTS } from './types'
import { createRecovery } from './utils'

export const recovery = defineStore({
  state: () => ({
    /** 插件异常修复界面状态（启动崩溃/运行期异常 → 弹出「卸除此插件并继续检测」） */
    recovery: createRecovery(),
    /** 用户已「暂不处理」的插件 id（避免同一运行期异常反复弹窗） */
    dismissedRecoveryIds: [] as string[],
  }),
  getters: {
    /** 连续修复失败达到上限：界面转为「查看日志 / 手动卸载」提示 */
    exhausted(): boolean {
      return this.recovery.attempts >= MAX_RECOVERY_ATTEMPTS
    },
  },
  actions: {
    /**
     * 订阅后端「插件异常」推送：`report_plugin_error`（运行期异常）会推送
     * `plugin-recovery-required`，据此弹出「卸除此插件并继续检测」修复界面。
     */
    async listen() {
      try {
        await listen<PluginRecoveryInfo>('plugin-recovery-required', (event) => {
          this.setRuntimeRecovery(event.payload)
        })
      }
      catch (err) {
        console.error('[Harness] failed to listen plugin-recovery-required:', err)
      }
    },

    /** 运行期插件异常：弹出修复对话框（应用仍在运行）。已「暂不处理」的同插件不再重复弹。 */
    setRuntimeRecovery(info: PluginRecoveryInfo) {
      if (info.plugins.length === 0)
        return
      if (info.plugins.some(id => this.dismissedRecoveryIds.includes(id)))
        return
      this.recovery = { required: true, info, attempts: this.recovery.attempts + 1, busy: false }
    },

    /**
     * 启动失败时尝试定位问题插件并弹出修复界面。
     * 能定位到具体插件 → 设置 `recovery`；定位不到则保持普通错误态（无插件可卸载）。
     *
     * `shouldCommit` 由调用方注入（例如「本次启动是否仍是最新一代」的场景守卫）：
     * 定位是异步的，期间可能已发生重启/退出，守卫返回 false 时丢弃结果。
     */
    async reviewStartupRecovery(logs: string[], shouldCommit?: () => boolean) {
      if (this.recovery.required || logs.length === 0)
        return
      try {
        const info = await invoke<PluginRecoveryInfo>('detect_plugin_recovery', { logs })
        if (shouldCommit && !shouldCommit())
          return
        if (info.plugins.length > 0) {
          this.recovery = {
            required: true,
            info,
            attempts: this.recovery.attempts + 1,
            busy: false,
          }
        }
      }
      catch (err) {
        console.error('[Harness] detect_plugin_recovery failed:', err)
      }
    },

    async recoverAndRedetect(action: 'upgrade' | 'remove') {
      const current = this.recovery
      if (current.busy || !current.required || !current.info?.plugins.length)
        return
      const ids = [...new Set(current.info.plugins)]
      current.busy = action
      current.upgradeError = undefined
      try {
        if (action === 'upgrade') {
          await invoke('upgrade_recovery_plugins', { ids })
        }
        else {
          for (const id of ids) {
            await invoke('recover_plugin', { id })
          }
        }
      }
      catch (err) {
        current.busy = false
        if (action === 'upgrade') {
          current.upgradeError = err instanceof Error ? err.message : String(err)
        }
        else {
          console.error('[Harness] recover_plugin failed:', err)
          current.attempts++
        }
        return
      }
      if (current !== this.recovery)
        return
      this.dismissedRecoveryIds = this.dismissedRecoveryIds.filter(x => !ids.includes(x))
      this.clear()
      await harness.restart()
    },

    /** 「暂不处理」：关闭修复界面并记住这些插件（运行期场景不阻断使用）。 */
    dismissRecovery() {
      if (this.recovery.info) {
        this.dismissedRecoveryIds = [
          ...new Set([...this.dismissedRecoveryIds, ...this.recovery.info.plugins]),
        ]
      }
      this.recovery = createRecovery()
    },

    /** 完全重置：清空定位信息、失败计数与已忽略列表（服务确认就绪/停止后调用）。 */
    reset() {
      this.recovery = createRecovery()
      this.dismissedRecoveryIds = []
    },

    /** 收起界面并清空定位信息，但保留 attempts（服务重启开始时调用）。 */
    clear() {
      this.recovery = createRecovery(this.recovery.attempts)
    },

    /**
     * 仅收起界面，保留 info 与 attempts（手动重启前调用）。
     * 若重启仍失败，boot 的 catch 会重新定位问题插件并再次弹出。
     */
    hide() {
      this.recovery = { ...this.recovery, required: false, busy: false }
    },
  },
})
