/** 核心来源：local = 用户 CLI 安装；app = 桌面端预打包 */
export type CoreSource = 'local' | 'app'

/** Rust 侧 service::core::HarnessCore 的序列化形态（camelCase） */
export interface HarnessCore {
  /** `local` | `app` | `app-bundled` | `app-<version>`（版本为干净 SemVer） */
  id: string
  source: CoreSource
  /** 干净 SemVer 版本号（不含 v 前缀；缺失为空串） */
  version: string
  /** 核心入口（cli path）：本地核心为 bin.js，预打包为安装目录 */
  path: string
  /** 「打开目录」入口：本地核心为包目录，预打包为安装/槽位目录；未下载为空 */
  dir: string
  /** 本地是否可用（文件在盘/可解析） */
  present: boolean
  /** 当前是否使用中 */
  active: boolean
  /** 能否卸载：磁盘上存在独立槽位目录才有落点；就地安装的激活副本没有槽位（issue #790） */
  removable: boolean
  /** 是否预览版（Pre-release label 或版本命名判定）：预览版不参与更新提示，仅列表展示 */
  preview: boolean
  /** 本地存在但 npm registry 已不再提供的历史槽位 */
  orphaned: boolean
  /** 随安装包分发的内核（离线包 `$Resources/dsh`）：面板置顶并标记「本地」，不可卸载 */
  bundled: boolean
  error?: string | null
}
