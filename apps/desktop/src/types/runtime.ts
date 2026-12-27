/** Rust 侧 `config::RuntimeInfo` 的序列化形态（snake_case） */
export interface RuntimeInfo {
  app_version: string
  /** 当前活动核心的版本号（本地读取，界面展示用） */
  dsh_version: string | null
  node_version: string
  service_url: string
  data_dir: string
  log_path: string
  platform: string
  arch: string
}

/** Rust 侧 `workflow::heap::HeapLimitInfo` 的序列化形态（snake_case） */
export interface HeapLimitInfo {
  /** 当前设置下进程实际会拿到的上限（MB）；NODE_OPTIONS percentage 等无法解析时为 null */
  effective_mb: number | null
  /** 随包运行时实测的上限（MB）；探测失败时为 null */
  runtime_max_mb: number | null
  /** 当前请求是否已被运行时上限收窄 */
  clamped: boolean
}

export type ToolSource = 'override' | 'user_env' | 'user_selected' | 'bundled' | 'missing'

export interface ToolchainCandidateCheck {
  path: string
  reason: string
}

export interface ToolchainToolInfo {
  tool: 'node' | 'npm' | 'pnpm'
  path: string | null
  node_path: string | null
  version: string | null
  source: ToolSource
  compatible: boolean
  reason: string | null
  user_detected: boolean
  user_path: string | null
  native?: boolean
  takeover_enabled: boolean
  takeover_available: boolean
  takeover_disabled: boolean
  takeover_reason: string | null
  candidates_checked: ToolchainCandidateCheck[]
  stderr: string | null
  last_effective_at: string | null
}

export interface ToolchainStatus {
  mode: string
  package_manager?: string
  override_paths?: {
    node?: string | null
    npm?: string | null
    pnpm?: string | null
  }
  node: ToolchainToolInfo
  npm: ToolchainToolInfo
  pnpm: ToolchainToolInfo
  node_path: string | null
  npm_cli: string | null
  pnpm_cli: string | null
  compatible: boolean
  modified_local_commands: boolean
  bin_dir: string
  cli_link_enabled: boolean
  path_registered: boolean
  managed_commands: string[]
  last_applied_at: string | null
  migration_diffs: string[]
  diagnostics: Record<string, string>
}

export interface PackageManagerStatus {
  preference: 'auto' | 'npm' | 'pnpm'
  npm: ToolchainToolInfo
  pnpm: ToolchainToolInfo
  diagnostics?: Record<string, string>
  restartRequired?: boolean
}
