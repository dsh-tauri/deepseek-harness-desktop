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
