/**
 * react-query 查询键集中定义。
 *
 * 查询键是「谁在读写同一份缓存」的契约：面板查询、store 的重启失效、后端事件
 * 写入缓存都按同一份字面量操作，散落各处会出现「失效不生效」的静默 bug。
 */
export const queryKeys = {
  appIdentifier: ['app_identifier'] as const,
  /** 是否由系统包管理器管理更新（发行版仓库构建，导航栏检查更新与自动更新开关共用） */
  distroManaged: ['distro_managed'] as const,
  taskManager: ['task_manager'] as const,
  taskManagerLogs: ['task_manager_logs'] as const,
  /** 运行时信息（版本 / 端口 / 路径，debug 面板） */
  info: ['info'] as const,
  /** CLI 链接状态（debug 面板） */
  cliStatus: ['cli_status'] as const,
  /** 工具链解析与接管状态（环境面板） */
  toolchainStatus: ['toolchain_status'] as const,
  /** 包管理器偏好与 npm/pnpm 解析状态（核心面板） */
  packageManager: ['package_manager'] as const,
  /** 服务内存上限的实际生效值与运行时实测上限（debug 面板 / 崩溃提示） */
  heapLimit: ['heap_limit'] as const,
  /** 开机自启开关 */
  launchOnLogin: ['launch_on_login'] as const,
  /** Harness 核心列表（local / app-<tag>） */
  cores: ['cores'] as const,
  /** 核心引擎是否以 asar 归档分发（设置 → 核心 → 高级选项） */
  coreAsar: ['core_asar'] as const,
  /** 已安装 dsh 插件列表（面板 / 配置对话框角标 / 导航栏共用） */
  plugins: ['plugins'] as const,
  /** 本地插件热重载开关与监听状态（插件面板） */
  localPluginHmr: ['local_plugin_hmr'] as const,
  /** dsh 档案列表 */
  profiles: ['profiles'] as const,
  /** 某一档案的可迁移插件与数据（迁移对话框，按源档案 id 区分） */
  profileMigration: (sourceId: string) => ['profile_migration', sourceId] as const,
  /** 当前档案的备份快照列表 */
  backups: ['backups'] as const,
  profileBackups: (profileId: string) => ['backups', profileId] as const,
  /** 数据目录状态与旧目录备份（issue #871） */
  dataDir: ['data_dir'] as const,
  /** 数据目录下的一级子项体积（issue #871） */
  dataDirEntries: ['data_dir_entries'] as const,
  /** 依赖（核心运行时）安装根（issue #1285） */
  dependenciesRoot: ['dependencies_root'] as const,
  remoteMachines: ['remote_machines'] as const,
  remoteAccount: ['remote_account'] as const,
  remoteDevices: (scope: string) => ['remote_devices', scope] as const,
  remoteEvents: ['remote_events'] as const,
  remoteCoreVersions: ['remote_core_versions'] as const,
  remoteCoreProfiles: (machineId: string) => ['remote_core_profiles', machineId] as const,
  remoteCoreInstance: (machineId: string) => ['remote_core_instance', machineId] as const,
  remoteCoreTarget: (machineId: string) => ['remote_core_target', machineId] as const,
} as const
