use super::constants::*;
use crate::AppHandle;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use tauri::{Emitter, Manager, Runtime};
use tauri_plugin_store::StoreExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Setting {
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default)]
    pub appearance: super::Appearance,
    pub installed: bool,
    pub port: u16,
    /// 服务监听地址：留空 = 默认 127.0.0.1；只接受具体 IPv4/IPv6 字面量，
    /// 通配地址在写入前被拒绝（见 [`parse_service_host`]）。
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub harness_max_heap_mb: Option<u32>,
    pub auto_start: bool,
    /// 是否自动更新桌面应用：开启时启动后轮询检查、发现新版本即静默下载，并在
    /// 退出时自动打开安装器。关闭后只剩「帮助 → 检查更新」这类用户显式发起的
    /// 更新链路，不再静默下载或强制安装（第三方打包与自行管理版本的用户需要，
    /// issue #1132）。
    #[serde(default = "default_auto_update")]
    pub auto_update: bool,
    pub language: String,
    /// 用户是否手动选过界面语言。
    ///
    /// `language` 恒有值（默认简体中文），单看它无法区分「用户选的」与「默认的」；
    /// 不区分就会把默认值当成显式选择下发给核心，让英文系统的用户被强制成中文。
    #[serde(default)]
    pub language_explicit: bool,
    #[serde(default)]
    pub dsh_pkg_commit: Option<String>,
    /// 已安装 Harness 发行版对应的 GitHub release tag（与 dsh_pkg_commit 配套，
    /// 用于甄别“记录滞后于文件”与“同版本热修”两种不一致）
    #[serde(default)]
    pub dsh_pkg_tag: Option<String>,
    /// 通过 npm 渠道安装的 Harness 核心版本（关闭 ASAR 时使用）
    #[serde(default)]
    pub dsh_core_version: Option<String>,
    /// 命令行集成开关：安装后在用户 PATH 中注册 `dsh` 命令
    #[serde(default = "default_cli_link_enabled")]
    pub cli_link_enabled: bool,
    /// 工具链接管模式：`auto` / `dsh_only_bundled` / `always_bundled`。
    #[serde(default = "default_toolchain_mode")]
    pub toolchain_mode: String,
    /// 环境页 Node/npm/pnpm 各自的接管开关；检测到用户兼容工具时自动关闭且不落盘。
    #[serde(default)]
    pub tool_takeover: ToolTakeoverSetting,
    /// 按任务/插件作用域保存的显式工具链覆盖（`default` 或档案/插件标识）。
    #[serde(default)]
    pub toolchain_overrides: BTreeMap<String, ToolchainOverrideSetting>,
    /// 用户先前选定且仍可用的工具链路径（覆盖失效后的回退候选）。
    #[serde(default)]
    pub toolchain_selected: ToolchainOverrideSetting,
    /// 预装插件引导是否已完成（确认安装或跳过都算完成，之后不再弹出）
    #[serde(default)]
    pub preinstall_done: bool,
    /// 上次引导结束时的清单 `plugins` 节内容指纹。资源清单每次安装都会被
    /// 强制覆盖、旧文件不复存在，只能把「上次看到的内容」记在这里，每次启动再比对：
    /// 内容有变更 → 重新进入预设引导。`None` = 老用户升级（无基线）→ 弹一次建立基线。
    #[serde(default)]
    pub preset_hash: Option<String>,
    /// 当前档案 id（`$DSH_HOME/profiles/<id>`），默认即桌面端内置的 `desktop`。
    #[serde(default = "default_active_profile")]
    pub active_profile: String,
    /// 活动核心的显式选择：`Some("local")` = 用户 CLI 安装的本地核心，
    /// `Some("app")` = 桌面端预打包核心；`None` = 自动（本地核心存在时优先）。
    #[serde(default)]
    pub active_core: Option<String>,
    /// 用户手动设置的服务端口（设置页「端口」输入，见 bridge::config）。
    /// 自动避让递增（配置端口被占 → 逐级顶高，见 workflow::launch）后，启动时
    /// 该端口空闲则回落回用户选择的值；`None` = 从未手动设置，回落目标为默认
    /// 端口（3080/3081）。避免端口只增不减、一路从 3080 漂到 3084+（issue #91）。
    #[serde(default)]
    pub manual_port: Option<u16>,
    /// 桌面主 WebView 的缩放比例。旧配置缺失时回落到 100%，读取与写入时均会
    /// 归一化到受支持的 50%–200% 范围和 10% 步长。
    #[serde(default = "default_zoom_factor")]
    pub zoom_factor: f64,
    /// 点击主窗口关闭按钮时的行为：`tray` = 隐藏到托盘继续驻留，`quit` = 直接退出应用。
    /// 附加窗口（新建窗口 / 远端弹窗）不驻留托盘，关闭即销毁，不受该设置影响。
    /// 只接受 `tray` / `quit` 两个字面量，读取与写入时均归一化，未知值回落 `tray`；
    /// 字段刻意用 `String` 而非 enum——任一字段反序列化失败会让整个 `Setting` 回落
    /// 默认，严格 enum 的一个意外值会连带清空端口/语言/档案等全部设置。
    #[serde(default = "default_close_action")]
    pub close_action: String,
    /// 保留备份份数（手动备份触发裁剪）。
    #[serde(default = "default_backup_retention_count")]
    pub backup_retention_count: u32,
    /// 备份是否包含凭据文件（`.credentials.yaml`）。
    #[serde(default)]
    pub backup_include_credentials: bool,
    #[serde(default)]
    pub force_xwayland: bool,
    /// 本地插件热重载：把已挂载的本地路径插件源码目录交给核心 HMR 监听，
    /// 源码改动即时生效（无需重启服务）。没有本地插件时不产生任何补丁层。
    #[serde(default = "default_local_plugin_hmr")]
    pub local_plugin_hmr: bool,
    /// 核心引擎的发行格式：开启时下载并以 asar 归档运行，关闭时改用解压后的目录核心。
    /// 只决定下载哪种资产；磁盘上实际是哪一种以文件为准（见 config::dependencies::binary_path_at）。
    #[serde(default = "default_core_asar")]
    pub core_asar: bool,
    /// 依赖（核心运行时）安装根：`None` = `<AppData>/dependencies`（issue #1285）。
    /// 记录绝对路径即可把约 1GB 的 dsh/pnpm/git 运行时搬出系统盘；入口与槽位布局不变。
    #[serde(default)]
    pub dependencies_root: Option<String>,
    /// 插件安装页「数据源」保存的 npm registry 地址（issue #1665）。
    ///
    /// 目前只做持久化，壳驱动的安装/升级/卸载与探测仍沿用 pnpm 自身配置；
    /// 后续接入消费侧时再读这份值。空值表示未填写。
    #[serde(default)]
    pub plugin_registry: Option<String>,
    /// 核心 npm 渠道使用的 registry 地址；空值表示按地区自动选择官方源或 npmmirror。
    #[serde(default)]
    pub core_npm_registry: Option<String>,
    /// 包管理器偏好：`auto` / `npm` / `pnpm`；影响本地核心探测、工具链解析与 CLI shim。
    #[serde(default = "default_package_manager")]
    pub package_manager: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ToolTakeoverSetting {
    pub node: bool,
    pub npm: bool,
    pub pnpm: bool,
}

impl Default for ToolTakeoverSetting {
    fn default() -> Self {
        Self {
            node: true,
            npm: true,
            pnpm: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolchainOverrideSetting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnpm: Option<String>,
}

impl Setting {
    /// 归一化后的监听地址；`None` = 默认回环。
    pub fn service_host(&self) -> Option<std::net::IpAddr> {
        parse_service_host(&self.host).ok().flatten()
    }

    pub fn package_manager_preference(&self) -> PackageManagerPreference {
        PackageManagerPreference::parse(&self.package_manager).unwrap_or_default()
    }
}

pub const ZOOM_FACTOR_MIN: f64 = 0.5;
pub const ZOOM_FACTOR_MAX: f64 = 2.0;
pub const ZOOM_FACTOR_STEP: f64 = 0.1;
pub const HARNESS_HEAP_MIN_MB: u32 = 1024;
pub const HARNESS_HEAP_MAX_MB: u32 = 32768;
pub const CLOSE_ACTION_TRAY: &str = "tray";
pub const CLOSE_ACTION_QUIT: &str = "quit";

pub fn normalize_harness_max_heap_mb(value: Option<u32>) -> Option<u32> {
    value.filter(|mb| (HARNESS_HEAP_MIN_MB..=HARNESS_HEAP_MAX_MB).contains(mb))
}

fn default_active_profile() -> String {
    crate::service::profile::DEFAULT_PROFILE.to_string()
}

/// 命令行集成默认开启（开发者工具场景，安装完成即可用）
fn default_cli_link_enabled() -> bool {
    true
}

pub const TOOLCHAIN_MODE_AUTO: &str = "auto";
pub const TOOLCHAIN_MODE_DSH_ONLY_BUNDLED: &str = "dsh_only_bundled";
pub const TOOLCHAIN_MODE_ALWAYS_BUNDLED: &str = "always_bundled";

pub const PACKAGE_MANAGER_AUTO: &str = "auto";
pub const PACKAGE_MANAGER_NPM: &str = "npm";
pub const PACKAGE_MANAGER_PNPM: &str = "pnpm";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageManagerPreference {
    #[default]
    Auto,
    Npm,
    Pnpm,
}

impl PackageManagerPreference {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            PACKAGE_MANAGER_AUTO => Some(Self::Auto),
            PACKAGE_MANAGER_NPM => Some(Self::Npm),
            PACKAGE_MANAGER_PNPM => Some(Self::Pnpm),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => PACKAGE_MANAGER_AUTO,
            Self::Npm => PACKAGE_MANAGER_NPM,
            Self::Pnpm => PACKAGE_MANAGER_PNPM,
        }
    }

    pub fn prefers_pnpm(self) -> bool {
        matches!(self, Self::Pnpm)
    }

    pub fn prefers_npm(self) -> bool {
        matches!(self, Self::Npm)
    }

    pub fn is_explicit(self) -> bool {
        !matches!(self, Self::Auto)
    }
}

fn default_package_manager() -> String {
    PACKAGE_MANAGER_AUTO.to_string()
}

pub fn normalize_package_manager(value: &str) -> String {
    PackageManagerPreference::parse(value)
        .unwrap_or_default()
        .as_str()
        .to_string()
}

pub fn package_manager_preference<R: Runtime>(app_handle: &AppHandle<R>) -> PackageManagerPreference {
    get_store_dat_setting(app_handle).package_manager_preference()
}

fn default_toolchain_mode() -> String {
    TOOLCHAIN_MODE_AUTO.to_string()
}

pub fn normalize_toolchain_mode(value: &str) -> String {
    match value {
        TOOLCHAIN_MODE_AUTO | TOOLCHAIN_MODE_DSH_ONLY_BUNDLED | TOOLCHAIN_MODE_ALWAYS_BUNDLED => {
            value.to_string()
        }
        _ => default_toolchain_mode(),
    }
}

/// 自动更新默认开启：与沿袭下来的「静默下载 + 退出时自动安装」行为一致，
/// 老 store 缺字段时不会被静默关掉。
fn default_auto_update() -> bool {
    true
}

/// 界面默认缩放为 100%。
pub fn default_zoom_factor() -> f64 {
    1.0
}

/// 默认关闭行为：隐藏到托盘继续驻留（D-09）。
pub fn default_close_action() -> String {
    CLOSE_ACTION_TRAY.to_string()
}

/// 默认保留备份份数：10 份。
pub fn default_backup_retention_count() -> u32 {
    10
}

/// 本地插件热重载默认开启：只有确实装了本地路径插件时才会产生监听目录，
/// 未使用该能力的用户完全不受影响。
pub fn default_local_plugin_hmr() -> bool {
    true
}

/// 核心引擎默认以 asar 归档分发：归档体积更小、解压更快，也是既有的安装形态。
pub fn default_core_asar() -> bool {
    true
}

/// 把外部或旧存储中的关闭行为收敛到白名单，未知值一律回落到默认行为。
///
/// 只做精确匹配：不做 `trim()`、不做大小写折叠——store 可被手工编辑、旧版本或其它
/// 平台写入，宽松匹配会让 `"quit "` / `"TRAY"` 这类值以非预期形态进入下游判断。
pub fn normalize_close_action(value: &str) -> String {
    match value {
        CLOSE_ACTION_TRAY | CLOSE_ACTION_QUIT => value.to_string(),
        _ => default_close_action(),
    }
}

/// 将外部或旧存储中的缩放值限制到桌面端支持的稳定步长。
pub fn normalize_zoom_factor(value: f64) -> f64 {
    if !value.is_finite() {
        return default_zoom_factor();
    }
    let clamped = value.clamp(ZOOM_FACTOR_MIN, ZOOM_FACTOR_MAX);
    let steps_per_unit = 1.0 / ZOOM_FACTOR_STEP;
    (clamped * steps_per_unit).round() / steps_per_unit
}

/// 归一化保留份数到有效范围 [1, 50]，未知/越界回落默认 10。
pub fn normalize_backup_retention(retention_count: u32) -> u32 {
    if retention_count == 0 || retention_count > 50 {
        default_backup_retention_count()
    } else {
        retention_count
    }
}

fn normalize_setting(setting: &mut Setting) {
    setting.proxy_url = super::proxy::normalize_proxy_url(&setting.proxy_url).unwrap_or_default();
    setting.host = parse_service_host(&setting.host)
        .map(service_host_value)
        .unwrap_or_default();
    setting.appearance.normalize();
    setting.zoom_factor = normalize_zoom_factor(setting.zoom_factor);
    setting.harness_max_heap_mb = normalize_harness_max_heap_mb(setting.harness_max_heap_mb);
    setting.close_action = normalize_close_action(&setting.close_action);
    setting.backup_retention_count = normalize_backup_retention(setting.backup_retention_count);
    setting.toolchain_mode = normalize_toolchain_mode(&setting.toolchain_mode);
    setting.dependencies_root = normalize_dependencies_root(setting.dependencies_root.take());
    setting.plugin_registry = setting
        .plugin_registry
        .take()
        .and_then(|value| normalize_plugin_registry(&value));
    setting.core_npm_registry = setting
        .core_npm_registry
        .take()
        .and_then(|value| normalize_plugin_registry(&value));
    setting.package_manager = normalize_package_manager(&setting.package_manager);
}

/// 数据源只保存 http(s) registry 根；空串与非法值都按未设置处理。
pub fn normalize_plugin_registry(value: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path().trim_end_matches('/')));
    }
    Some(url.to_string())
}

/// 依赖根归一化：空白视为未设置（注册表/store 可被手工编辑成空串）。
fn normalize_dependencies_root(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// 默认服务端口：debug 构建与生产隔离，避免开发时与已运行的桌面端争用 3080。
pub fn default_port() -> u16 {
    if cfg!(debug_assertions) {
        DSH_DEV_PORT
    } else {
        DSH_PORT
    }
}

impl Default for Setting {
    fn default() -> Self {
        Self {
            proxy_url: String::new(),
            appearance: super::Appearance::default(),
            installed: false,
            port: default_port(),
            host: String::new(),
            harness_max_heap_mb: None,
            auto_start: true,
            auto_update: default_auto_update(),
            language: super::i18n::DEFAULT_LANGUAGE.to_string(),
            language_explicit: false,
            dsh_pkg_commit: None,
            dsh_pkg_tag: None,
            dsh_core_version: None,
            cli_link_enabled: default_cli_link_enabled(),
            toolchain_mode: default_toolchain_mode(),
            tool_takeover: ToolTakeoverSetting::default(),
            toolchain_overrides: BTreeMap::new(),
            toolchain_selected: ToolchainOverrideSetting::default(),
            preinstall_done: false,
            preset_hash: None,
            active_profile: default_active_profile(),
            active_core: None,
            manual_port: None,
            zoom_factor: default_zoom_factor(),
            close_action: default_close_action(),
            backup_retention_count: default_backup_retention_count(),
            backup_include_credentials: false,
            force_xwayland: false,
            local_plugin_hmr: default_local_plugin_hmr(),
            core_asar: default_core_asar(),
            dependencies_root: None,
            plugin_registry: None,
            core_npm_registry: None,
            package_manager: default_package_manager(),
        }
    }
}

pub fn is_e2e_run() -> bool {
    std::env::var_os(E2E_PORT_ENV_VAR).is_some_and(|v| !v.is_empty())
}

pub(crate) fn e2e_app_data_dir() -> Result<Option<std::path::PathBuf>, String> {
    resolve_e2e_app_data_dir(is_e2e_run(), std::env::var_os("DSH_E2E_HOME").as_deref())
}

fn resolve_e2e_app_data_dir(
    e2e: bool,
    home: Option<&std::ffi::OsStr>,
) -> Result<Option<std::path::PathBuf>, String> {
    if !e2e {
        return Ok(None);
    }
    let home = home
        .map(std::path::Path::new)
        .filter(|home| home.is_absolute())
        .ok_or_else(|| {
            "STARTUP_E2E_HOME_INVALID: DSH_E2E_HOME must be a non-empty absolute path".to_string()
        })?;
    Ok(Some(home.join("app-data")))
}

/// 当前进程应使用的 Store 持久化文件名（生产 / 开发 / E2E 三方隔离的唯一真值）。
///
/// store（端口、installed、active_core、窗口几何等）属于「应用数据」而非共用核心：
/// 生产默认 3080、开发默认 3081，共用一份 store 会让两边端口一路漂移并相互污染状态；
/// E2E 若复用开发文件，用例写入的窗口几何会覆盖用户正在使用的开发版配置。
pub fn store_dat_file_name() -> &'static str {
    resolve_store_dat_file(is_e2e_run(), cfg!(debug_assertions))
}

/// `store_dat_file_name` 的纯函数内核：把「是否 E2E」「是否 debug」映射到文件名。
fn resolve_store_dat_file(e2e: bool, debug: bool) -> &'static str {
    if e2e {
        STORE_DAT_TEST_FILE
    } else if debug {
        STORE_DAT_DEV_FILE
    } else {
        STORE_DAT_FILE
    }
}

fn setting_write_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// 首装检测结果（进程内缓存）：`true` = 本次启动时 store 持久化文件尚不存在，
/// 即桌面端首次安装/首次启动（无论是否装过 dsh CLI——后者正是需要隔离的
/// 场景：CLI 侧的大量插件/补丁不应涌入桌面端档案）。
static FIRST_INSTALL: OnceLock<bool> = OnceLock::new();

/// 首装检测：store 持久化文件不存在 → 桌面端首次安装。
///
/// 必须在窗口创建与任何 store 写入之前调用一次（builder setup 最先）：窗口
/// 几何恢复/退出保存都会写 store 并创建文件，判定晚于它们会把首装误判为升级。
/// 判定结果进程内缓存，之后任何时点读取都拿到本次启动的同一结论。
pub fn detect_first_install<R: Runtime>(app_handle: &AppHandle<R>) -> bool {
    detect_first_install_at(app_handle.path().app_data_dir().ok().as_deref())
}

pub(crate) fn detect_first_install_at(app_data: Option<&std::path::Path>) -> bool {
    *FIRST_INSTALL
        .get_or_init(|| app_data.is_some_and(|dir| !dir.join(store_dat_file_name()).exists()))
}

pub(crate) fn unwrap_json_value(
    value: &serde_json::Value,
) -> std::borrow::Cow<'_, serde_json::Value> {
    value
        .as_str()
        .and_then(|text| serde_json::from_str(text).ok())
        .map(std::borrow::Cow::Owned)
        .unwrap_or(std::borrow::Cow::Borrowed(value))
}

pub(crate) fn setting_from_value(value: Option<&serde_json::Value>) -> Setting {
    let mut setting = value
        .and_then(|value| {
            let unwrapped = unwrap_json_value(value);
            Setting::deserialize(unwrapped.as_ref()).ok()
        })
        .unwrap_or_default();
    normalize_setting(&mut setting);
    setting
}

pub(crate) fn read_store_dat_setting<R: Runtime>(app_handle: &AppHandle<R>) -> Setting {
    let store = app_handle
        .store(store_dat_file_name())
        .expect("Failed to load store");
    let raw = store.get(STORE_SETTING_KEY);
    setting_from_value(raw.as_ref())
}

fn write_store_dat_setting<R: Runtime>(
    app_handle: &AppHandle<R>,
    setting: &Setting,
) -> Result<serde_json::Value, String> {
    let store = app_handle
        .store(store_dat_file_name())
        .map_err(|error| format!("SETTING_STORE_UNAVAILABLE: {error}"))?;
    let value =
        serde_json::to_value(setting).map_err(|error| format!("SETTING_SERIALIZE: {error}"))?;
    store.set(STORE_SETTING_KEY, value.clone());
    // 保存失败必须让调用方看得见：迁移这类流程要靠这个错误回滚，panic 会把回滚路径一起带走。
    store
        .save()
        .map_err(|error| format!("SETTING_SAVE_FAILED: {error}"))?;
    Ok(value)
}

fn emit_setting<R: Runtime>(app_handle: &AppHandle<R>, value: &serde_json::Value) {
    app_handle
        .emit("setting_updated", value)
        .expect("Failed to emit event");
}

fn preserve_persisted_fields(mut replacement: Setting, current: &Setting) -> Setting {
    replacement.active_profile.clone_from(&current.active_profile);
    replacement.active_core.clone_from(&current.active_core);
    replacement.proxy_url.clone_from(&current.proxy_url);
    replacement.appearance.clone_from(&current.appearance);
    replacement.zoom_factor = normalize_zoom_factor(current.zoom_factor);
    replacement.harness_max_heap_mb = normalize_harness_max_heap_mb(current.harness_max_heap_mb);
    replacement.close_action = normalize_close_action(&current.close_action);
    replacement.auto_update = current.auto_update;
    replacement.language_explicit = current.language_explicit;
    replacement.force_xwayland = current.force_xwayland;
    replacement.local_plugin_hmr = current.local_plugin_hmr;
    replacement.core_asar = current.core_asar;
    replacement.toolchain_mode.clone_from(&current.toolchain_mode);
    replacement.tool_takeover = current.tool_takeover.clone();
    replacement.toolchain_overrides = current.toolchain_overrides.clone();
    replacement.toolchain_selected = current.toolchain_selected.clone();
    replacement.dependencies_root.clone_from(&current.dependencies_root);
    replacement.plugin_registry.clone_from(&current.plugin_registry);
    replacement.dsh_core_version.clone_from(&current.dsh_core_version);
    replacement.core_npm_registry.clone_from(&current.core_npm_registry);
    replacement.package_manager.clone_from(&current.package_manager);
    replacement
}

/// 兼容旧调用方的整对象写入，但始终保留锁内读到的最新缩放、关窗动作与本地
/// 插件热重载等持久字段，避免长流程用陈旧 `Setting` 覆盖精确更新路径刚写入的值（丢更新）。
pub fn set_store_dat_setting<R: Runtime>(app_handle: &AppHandle<R>, mut setting: Setting) {
    let value = {
        let _guard = setting_write_lock()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = read_store_dat_setting(app_handle);
        setting = preserve_persisted_fields(setting, &current);
        normalize_setting(&mut setting);
        write_store_dat_setting(app_handle, &setting).unwrap_or_else(|error| panic!("{error}"))
    };
    emit_setting(app_handle, &value);
}

/// 在一个短临界区内读取、修改并写回设置，避免多个精确字段更新彼此丢失。
pub fn update_store_dat_setting<R: Runtime, F>(app_handle: &AppHandle<R>, update: F) -> Setting
where
    F: FnOnce(&mut Setting),
{
    try_update_store_dat_setting(app_handle, update).unwrap_or_else(|error| panic!("{error}"))
}

/// [`update_store_dat_setting`] 的可失败版本：需要回滚的流程用它，避免 panic 越过回滚。
pub fn try_update_store_dat_setting<R: Runtime, F>(
    app_handle: &AppHandle<R>,
    update: F,
) -> Result<Setting, String>
where
    F: FnOnce(&mut Setting),
{
    let (setting, value) = try_stage_store_dat_setting(app_handle, update)?;
    emit_setting(app_handle, &value);
    Ok(setting)
}

/// 写入设置但不发送 `setting_updated` 事件：供「先应用资源，成功后再广播」的事务流程使用。
pub fn try_stage_store_dat_setting<R: Runtime, F>(
    app_handle: &AppHandle<R>,
    update: F,
) -> Result<(Setting, serde_json::Value), String>
where
    F: FnOnce(&mut Setting),
{
    let (setting, value) = {
        let _guard = setting_write_lock()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut setting = read_store_dat_setting(app_handle);
        update(&mut setting);
        normalize_setting(&mut setting);
        let value = write_store_dat_setting(app_handle, &setting)?;
        (setting, value)
    };
    Ok((setting, value))
}

/// 广播已经落盘的设置值（配合 [`try_stage_store_dat_setting`]）。
pub fn emit_staged_setting<R: Runtime>(app_handle: &AppHandle<R>, value: &serde_json::Value) {
    emit_setting(app_handle, value);
}

fn restore_changed_value(current: &mut serde_json::Value, old: &serde_json::Value, attempted: &serde_json::Value) {
    if old == attempted {
        return;
    }
    if let (Some(current_obj), Some(old_obj), Some(attempted_obj)) = (
        current.as_object_mut(),
        old.as_object(),
        attempted.as_object(),
    ) {
        let mut keys: Vec<String> = old_obj.keys().cloned().collect();
        keys.extend(attempted_obj.keys().cloned());
        keys.sort();
        keys.dedup();
        for key in keys {
            match (old_obj.get(&key), attempted_obj.get(&key)) {
                (Some(old_value), Some(attempted_value)) if old_value != attempted_value => {
                    if let Some(current_value) = current_obj.get_mut(&key) {
                        restore_changed_value(current_value, old_value, attempted_value);
                    } else {
                        current_obj.insert(key, old_value.clone());
                    }
                }
                (Some(old_value), None) => {
                    if !current_obj.contains_key(&key) {
                        current_obj.insert(key, old_value.clone());
                    }
                }
                (None, Some(attempted_value)) => {
                    if current_obj.get(&key) == Some(attempted_value) {
                        current_obj.remove(&key);
                    }
                }
                _ => {}
            }
        }
    } else {
        *current = old.clone();
    }
}

fn apply_changed_value(current: &mut serde_json::Value, base: &serde_json::Value, target: &serde_json::Value) {
    if base == target {
        return;
    }
    if let (Some(current_obj), Some(base_obj), Some(target_obj)) = (
        current.as_object_mut(),
        base.as_object(),
        target.as_object(),
    ) {
        let mut keys: Vec<String> = base_obj.keys().cloned().collect();
        keys.extend(target_obj.keys().cloned());
        keys.sort();
        keys.dedup();
        for key in keys {
            match (base_obj.get(&key), target_obj.get(&key)) {
                (Some(base_value), Some(target_value)) if base_value != target_value => {
                    if let Some(current_value) = current_obj.get_mut(&key) {
                        apply_changed_value(current_value, base_value, target_value);
                    } else {
                        current_obj.insert(key, target_value.clone());
                    }
                }
                (None, Some(target_value)) => {
                    current_obj.insert(key, target_value.clone());
                }
                (Some(_), None) => {
                    current_obj.remove(&key);
                }
                _ => {}
            }
        }
    } else {
        *current = target.clone();
    }
}

/// 只把 old -> attempted 之间变化的字段应用到当前设置，保留并发入口已保存的
/// 其他字段；用于事务暂存阶段，避免用旧快照整份覆盖设置。
pub fn stage_changed_setting_fields<R: Runtime>(
    app_handle: &AppHandle<R>,
    old: &Setting,
    attempted: &Setting,
) -> Result<(Setting, serde_json::Value), String> {
    let old_value =
        serde_json::to_value(old).map_err(|error| format!("SETTING_SERIALIZE: {error}"))?;
    let attempted_value =
        serde_json::to_value(attempted).map_err(|error| format!("SETTING_SERIALIZE: {error}"))?;
    try_stage_store_dat_setting(app_handle, |current| {
        let Ok(mut current_value) = serde_json::to_value(&*current) else {
            return;
        };
        apply_changed_value(&mut current_value, &old_value, &attempted_value);
        if let Ok(next) = serde_json::from_value::<Setting>(current_value) {
            *current = next;
        }
    })
}

/// 只回滚本事务尝试修改的字段：读取当前设置，把 old -> attempted 之间变化的
/// 字段恢复为 old，其他字段（包括并发入口刚保存的设置）原样保留。
pub fn rollback_changed_setting_fields<R: Runtime>(
    app_handle: &AppHandle<R>,
    old: &Setting,
    attempted: &Setting,
) -> Result<Setting, String> {
    let old_value =
        serde_json::to_value(old).map_err(|error| format!("SETTING_SERIALIZE: {error}"))?;
    let attempted_value =
        serde_json::to_value(attempted).map_err(|error| format!("SETTING_SERIALIZE: {error}"))?;
    try_stage_store_dat_setting(app_handle, |current| {
        let Ok(mut current_value) = serde_json::to_value(&*current) else {
            return;
        };
        restore_changed_value(&mut current_value, &old_value, &attempted_value);
        if let Ok(restored) = serde_json::from_value::<Setting>(current_value) {
            *current = restored;
        }
    })
    .map(|(setting, _)| setting)
}

pub fn get_store_dat_setting<R: Runtime>(app_handle: &AppHandle<R>) -> Setting {
    let _guard = setting_write_lock()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    read_store_dat_setting(app_handle)
}

/// 已安装 Harness 发行版对应的 GitHub release commit hash
pub fn get_dsh_pkg_commit<R: Runtime>(app_handle: &AppHandle<R>) -> Option<String> {
    get_store_dat_setting(app_handle).dsh_pkg_commit
}

/// 已安装 Harness 发行版对应的 GitHub release tag
pub fn get_dsh_pkg_tag<R: Runtime>(app_handle: &AppHandle<R>) -> Option<String> {
    get_store_dat_setting(app_handle).dsh_pkg_tag
}

pub fn set_dsh_pkg_identity(app_handle: &AppHandle, commit: String, tag: String) {
    update_store_dat_setting(app_handle, |setting| {
        setting.dsh_pkg_commit = Some(commit);
        setting.dsh_pkg_tag = Some(tag);
    });
}

pub fn get_dsh_core_version<R: Runtime>(app_handle: &AppHandle<R>) -> Option<String> {
    get_store_dat_setting(app_handle)
        .dsh_core_version
        .and_then(|value| normalize_core_version(&value))
}

pub fn set_dsh_core_version(app_handle: &AppHandle, version: &str) {
    update_store_dat_setting(app_handle, |setting| {
        setting.dsh_core_version = Some(version.to_string());
    });
}

pub fn normalize_core_version(value: &str) -> Option<String> {
    let raw = value.trim();
    let mut version = raw;
    let mut build_suffix = false;
    if let Some(rest) = raw.strip_prefix("dsh-") {
        version = rest.strip_prefix("src-").unwrap_or(rest);
        build_suffix = true;
    } else if let Some(rest) = raw.strip_prefix("src-") {
        version = rest;
    }
    let without_build = || {
        version
            .rsplit_once('-')
            .filter(|(_, tail)| !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()))
            .map(|(head, _)| head)
    };
    let candidate = if build_suffix {
        without_build().unwrap_or(version)
    } else if semver::Version::parse(version).is_ok() {
        version
    } else {
        without_build().unwrap_or(version)
    };
    semver::Version::parse(candidate)
        .ok()
        .map(|parsed| parsed.to_string())
}

pub fn get_core_npm_registry(app_handle: &AppHandle) -> Option<String> {
    get_store_dat_setting(app_handle).core_npm_registry
}

#[cfg(test)]
mod tests {
    use super::{
        default_close_action, default_zoom_factor, normalize_close_action,
        normalize_package_manager, normalize_plugin_registry, normalize_setting,
        normalize_zoom_factor, PackageManagerPreference,
        preserve_persisted_fields, resolve_e2e_app_data_dir,
        apply_changed_value, resolve_store_dat_file, restore_changed_value, setting_from_value,
        unwrap_json_value, Setting, STORE_DAT_DEV_FILE,
        STORE_DAT_FILE, STORE_DAT_TEST_FILE, ZOOM_FACTOR_MAX, ZOOM_FACTOR_MIN,
    };

    #[test]
    fn rollback_restores_only_fields_modified_by_the_transaction() {
        let old = serde_json::json!({
            "active_profile": "A",
            "toolchain_mode": "auto",
            "local_plugin_hmr": true
        });
        let attempted = serde_json::json!({
            "active_profile": "A",
            "toolchain_mode": "always_bundled",
            "local_plugin_hmr": true
        });
        let mut current = serde_json::json!({
            "active_profile": "B",
            "toolchain_mode": "always_bundled",
            "local_plugin_hmr": false
        });
        restore_changed_value(&mut current, &old, &attempted);
        assert_eq!(
            current,
            serde_json::json!({
                "active_profile": "B",
                "toolchain_mode": "auto",
                "local_plugin_hmr": false
            })
        );
    }

    #[test]
    fn wholesale_setting_writes_preserve_toolchain_fields() {
        let mut current = Setting::default();
        current.toolchain_mode = "always_bundled".to_string();
        current.tool_takeover.node = false;
        current.toolchain_overrides.insert(
            "profile-demo".to_string(),
            super::ToolchainOverrideSetting {
                node: Some("D:\\node.exe".into()),
                npm: None,
                pnpm: None,
            },
        );
        current.toolchain_selected.npm = Some("D:\\npm-cli.js".into());

        let replacement = preserve_persisted_fields(Setting::default(), &current);

        assert_eq!(replacement.toolchain_mode, "always_bundled");
        assert!(!replacement.tool_takeover.node);
        assert!(replacement.toolchain_overrides.contains_key("profile-demo"));
        assert_eq!(replacement.toolchain_selected.npm.as_deref(), Some("D:\\npm-cli.js"));
    }

    #[test]
    fn staging_applies_only_changed_fields_and_keeps_concurrent_values() {
        let old = serde_json::json!({
            "active_profile": "A",
            "toolchain_mode": "auto",
            "local_plugin_hmr": true
        });
        let attempted = serde_json::json!({
            "active_profile": "A",
            "toolchain_mode": "always_bundled",
            "local_plugin_hmr": true
        });
        let mut current = serde_json::json!({
            "active_profile": "B",
            "toolchain_mode": "auto",
            "local_plugin_hmr": false
        });
        apply_changed_value(&mut current, &old, &attempted);
        assert_eq!(
            current,
            serde_json::json!({
                "active_profile": "B",
                "toolchain_mode": "always_bundled",
                "local_plugin_hmr": false
            })
        );
    }

    #[test]
    fn host_defaults_empty_and_normalizes_persisted_values() {
        let legacy = serde_json::json!({
            "installed": true,
            "port": 4099,
            "auto_start": true,
            "language": "zh-CN"
        });
        let setting = setting_from_value(Some(&legacy));
        assert_eq!(setting.host, "");
        assert_eq!(setting.service_host(), None);

        for (raw, expected) in [
            (" 192.168.1.20 ", "192.168.1.20"),
            ("::1", "::1"),
            ("::ffff:127.0.0.1", "127.0.0.1"),
            ("0.0.0.0", ""),
            ("::", ""),
            ("localhost", ""),
            ("not-an-ip", ""),
        ] {
            let mut value = legacy.clone();
            value["host"] = serde_json::Value::String(raw.into());
            assert_eq!(
                setting_from_value(Some(&value)).host,
                expected,
                "stored host {raw} should normalize to {expected:?}"
            );
        }
    }

    #[test]
    fn e2e_app_data_requires_an_absolute_scratch_home() {
        for home in [
            None,
            Some(""),
            Some(" "),
            Some("scratch"),
            Some("./scratch"),
        ] {
            let error = resolve_e2e_app_data_dir(true, home.map(std::ffi::OsStr::new)).unwrap_err();
            assert_eq!(
                error,
                "STARTUP_E2E_HOME_INVALID: DSH_E2E_HOME must be a non-empty absolute path"
            );
        }
        #[cfg(windows)]
        for home in [r"C:scratch", r"\scratch"] {
            assert!(resolve_e2e_app_data_dir(true, Some(std::ffi::OsStr::new(home))).is_err());
        }
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve_e2e_app_data_dir(true, Some(home.path().as_os_str())).unwrap(),
            Some(home.path().join("app-data"))
        );
        assert!(!home.path().join("app-data").exists());
    }

    #[test]
    fn normal_runs_ignore_e2e_home() {
        let home = tempfile::tempdir().unwrap();
        for candidate in [
            None,
            Some(std::ffi::OsStr::new("")),
            Some(std::ffi::OsStr::new("scratch")),
            Some(home.path().as_os_str()),
        ] {
            assert_eq!(resolve_e2e_app_data_dir(false, candidate), Ok(None));
        }
    }

    #[test]
    fn store_dat_file_name_isolates_the_three_modes() {
        assert_eq!(resolve_store_dat_file(true, true), STORE_DAT_TEST_FILE);
        assert_eq!(resolve_store_dat_file(true, false), STORE_DAT_TEST_FILE);
        assert_eq!(resolve_store_dat_file(false, true), STORE_DAT_DEV_FILE);
        assert_eq!(resolve_store_dat_file(false, false), STORE_DAT_FILE);
    }

    /// 三方文件名必须互不相同：任何一处塌缩都会让某一方改写另一方的用户状态。
    #[test]
    fn store_dat_file_names_are_pairwise_distinct() {
        let names = [STORE_DAT_FILE, STORE_DAT_DEV_FILE, STORE_DAT_TEST_FILE];
        for (i, a) in names.iter().enumerate() {
            for b in names.iter().skip(i + 1) {
                assert_ne!(a, b, "Store 文件名重复：{a} 与 {b}");
            }
        }
    }

    #[test]
    fn zoom_factor_defaults_for_legacy_settings() {
        let setting: Setting = serde_json::from_value(serde_json::json!({
            "installed": true,
            "port": 3080,
            "auto_start": true,
            "language": "en-US"
        }))
        .expect("legacy setting should deserialize");

        assert_eq!(setting.zoom_factor, default_zoom_factor());
    }

    #[test]
    fn zoom_factor_is_clamped_and_rounded() {
        assert_eq!(normalize_zoom_factor(0.1), ZOOM_FACTOR_MIN);
        assert_eq!(normalize_zoom_factor(3.0), ZOOM_FACTOR_MAX);
        assert!((normalize_zoom_factor(1.14) - 1.1).abs() < f64::EPSILON);
        let canonical = normalize_zoom_factor(1.16);
        assert_eq!(canonical, 1.2);
        assert_eq!(serde_json::to_string(&canonical).unwrap(), "1.2");
    }

    #[test]
    fn invalid_zoom_factor_resets_to_default() {
        assert_eq!(normalize_zoom_factor(f64::NAN), default_zoom_factor());
        assert_eq!(normalize_zoom_factor(f64::INFINITY), default_zoom_factor());
    }

    #[test]
    fn malformed_appearance_preserves_operational_settings() {
        for (appearance, expected) in [
            (
                serde_json::json!({ "palette": "nord", "terminal": true, "opacity": 77.5 }),
                ("nord", true, 78),
            ),
            (
                serde_json::json!({ "opacity": 300 }),
                ("default", false, 100),
            ),
            (serde_json::json!({ "opacity": -1 }), ("default", false, 20)),
            (
                serde_json::json!({ "opacity": "70" }),
                ("default", false, 100),
            ),
            (
                serde_json::json!({ "opacity": null }),
                ("default", false, 100),
            ),
            (
                serde_json::json!({ "palette": [], "terminal": "true", "opacity": 64 }),
                ("default", false, 64),
            ),
            (serde_json::json!(null), ("default", false, 100)),
            (serde_json::json!([]), ("default", false, 100)),
            (serde_json::json!("invalid"), ("default", false, 100)),
        ] {
            let mut object = serde_json::json!({
                "installed": true,
                "port": 4099,
                "manual_port": 4099,
                "auto_start": false,
                "language": "en-US",
                "active_profile": "custom-profile",
                "active_core": "app",
                "dsh_pkg_commit": "saved-core",
                "dsh_pkg_tag": "saved-release",
                "preinstall_done": true,
                "cli_link_enabled": false,
                "harness_max_heap_mb": 2048,
                "zoom_factor": 1.2,
                "close_action": "quit"
            });
            object["appearance"] = appearance;
            for value in [
                object.clone(),
                serde_json::Value::String(object.to_string()),
            ] {
                let setting = setting_from_value(Some(&value));
                assert_eq!(setting.appearance.palette, expected.0, "{value}");
                assert_eq!(setting.appearance.terminal, expected.1, "{value}");
                assert_eq!(setting.appearance.opacity, expected.2, "{value}");
                let saved = serde_json::to_value(setting).unwrap();
                for (key, expected) in object.as_object().unwrap() {
                    if key != "appearance" {
                        assert_eq!(&saved[key], expected, "{key} changed for {value}");
                    }
                }
            }
        }
    }

    #[test]
    fn settings_decode_object_and_wrapped_object_with_same_normalization() {
        let object = serde_json::json!({
            "installed": true,
            "port": 4099,
            "auto_start": false,
            "language": "en-US",
            "zoom_factor": 1.16,
            "harness_max_heap_mb": 32769,
            "close_action": "QUIT",
            "backup_retention_count": 51
        });
        let wrapped = serde_json::Value::String(object.to_string());
        for value in [&object, &wrapped] {
            let setting = setting_from_value(Some(value));
            assert!(setting.installed);
            assert_eq!(setting.port, 4099);
            assert!(!setting.auto_start);
            assert_eq!(setting.language, "en-US");
            assert_eq!(setting.zoom_factor, 1.2);
            assert_eq!(setting.harness_max_heap_mb, None);
            assert_eq!(setting.close_action, "tray");
            assert_eq!(setting.backup_retention_count, 10);
            assert_eq!(setting.active_profile, "desktop");
        }
    }

    #[test]
    fn settings_decode_invalid_shapes_keep_chinese_default_language() {
        let invalid = [
            serde_json::Value::Null,
            serde_json::json!([]),
            serde_json::json!({}),
            serde_json::json!("not json"),
            serde_json::json!("null"),
            serde_json::json!({
                "installed": true,
                "port": 4099,
                "auto_start": true
            }),
        ];
        for value in &invalid {
            let setting = setting_from_value(Some(value));
            assert!(!setting.installed);
            assert_eq!(setting.language, "zh-CN");
            assert_eq!(setting.active_profile, "desktop");
            assert_eq!(setting.close_action, "tray");
        }
        assert_eq!(setting_from_value(None).language, "zh-CN");
    }

    #[test]
    fn unwrap_json_value_borrows_objects_and_parses_strings_once() {
        let object = serde_json::json!({ "port": 4099 });
        assert!(matches!(
            unwrap_json_value(&object),
            std::borrow::Cow::Borrowed(value) if std::ptr::eq(value, &object)
        ));
        let wrapped = serde_json::json!(object.to_string());
        assert_eq!(unwrap_json_value(&wrapped).as_ref(), &object);
        let invalid = serde_json::json!("not json");
        assert_eq!(unwrap_json_value(&invalid).as_ref(), &invalid);
        let nested = serde_json::json!(wrapped.to_string());
        assert_eq!(unwrap_json_value(&nested).as_ref(), &wrapped);
    }

    #[test]
    fn settings_normalization_preserves_boundary_values_and_unrelated_fields() {
        for heap_mb in [1024, 32768] {
            for retention in [1, 50] {
                let mut setting = Setting {
                    language: "custom-language".to_string(),
                    port: 4099,
                    zoom_factor: f64::NEG_INFINITY,
                    harness_max_heap_mb: Some(heap_mb),
                    close_action: "quit".to_string(),
                    backup_retention_count: retention,
                    backup_include_credentials: true,
                    ..Default::default()
                };
                normalize_setting(&mut setting);
                assert_eq!(setting.harness_max_heap_mb, Some(heap_mb));
                assert_eq!(setting.backup_retention_count, retention);
                assert_eq!(setting.zoom_factor, 1.0);
                assert_eq!(setting.close_action, "quit");
                assert_eq!(setting.language, "custom-language");
                assert_eq!(setting.port, 4099);
                assert!(setting.backup_include_credentials);
            }
        }
        for heap_mb in [0, 1023, 32769, u32::MAX] {
            let mut setting = Setting {
                harness_max_heap_mb: Some(heap_mb),
                backup_retention_count: 0,
                ..Default::default()
            };
            normalize_setting(&mut setting);
            assert_eq!(setting.harness_max_heap_mb, None);
            assert_eq!(setting.backup_retention_count, 10);
        }
    }

    #[test]
    fn auto_update_defaults_on_and_survives_full_setting_writes() {
        let legacy: Setting = serde_json::from_value(serde_json::json!({
            "installed": true,
            "port": 3080,
            "auto_start": true,
            "language": "zh-CN"
        }))
        .expect("legacy setting should deserialize");
        assert!(
            legacy.auto_update,
            "旧配置缺失 auto_update 时应回落默认开启，不能静默关掉老用户的自更新"
        );

        let merged = preserve_persisted_fields(
            Setting::default(),
            &Setting {
                auto_update: false,
                ..Default::default()
            },
        );
        assert!(
            !merged.auto_update,
            "整对象写入不得把用户显式关闭的自动更新翻回开启"
        );
    }

    #[test]
    fn core_asar_defaults_on_and_survives_stale_full_writes() {
        let legacy: Setting = serde_json::from_value(serde_json::json!({
            "installed": true,
            "port": 3080,
            "auto_start": true,
            "language": "zh-CN"
        }))
        .expect("legacy setting should deserialize");
        assert!(
            legacy.core_asar,
            "旧配置缺失 core_asar 时应回落默认的 asar 核心，不能把老用户静默切到目录核心"
        );

        let current = Setting {
            core_asar: false,
            ..Default::default()
        };
        let merged = preserve_persisted_fields(Setting::default(), &current);
        assert!(
            !merged.core_asar,
            "整对象写入不得把用户显式关闭的 ASAR 开关翻回开启"
        );
    }

    #[test]
    fn force_xwayland_survives_stale_replacement_and_store_reload() {
        let mut legacy = serde_json::to_value(Setting::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("force_xwayland");
        let stale: Setting = serde_json::from_value(legacy).unwrap();
        assert!(!stale.force_xwayland);
        for enabled in [true, false] {
            let current = Setting {
                force_xwayland: enabled,
                ..Default::default()
            };
            let replacement = Setting {
                force_xwayland: !enabled,
                language: "en-US".into(),
                ..stale.clone()
            };
            let merged = preserve_persisted_fields(replacement, &current);
            let saved = serde_json::to_value(&merged).unwrap();
            for raw in [saved.clone(), serde_json::Value::String(saved.to_string())] {
                let loaded: Setting =
                    serde_json::from_value(unwrap_json_value(&raw).into_owned()).unwrap();
                assert_eq!(loaded.force_xwayland, enabled);
                assert_eq!(loaded.language, "en-US");
            }
        }
    }

    #[test]
    fn legacy_full_setting_write_preserves_latest_fields() {
        let stale = Setting {
            installed: true,
            language: "en-US".to_string(),
            port: 4099,
            harness_max_heap_mb: Some(1024),
            backup_retention_count: 50,
            dsh_pkg_commit: Some("new-commit".to_string()),
            dsh_pkg_tag: Some("new-tag".to_string()),
            zoom_factor: 0.8,
            close_action: "quit".to_string(),
            auto_update: false,
            local_plugin_hmr: false,
            ..Default::default()
        };

        let current = Setting {
            proxy_url: "socks5h://127.0.0.1:1080".to_string(),
            appearance: super::super::Appearance {
                palette: "nord".into(),
                terminal: true,
                opacity: 70,
                blur: true,
                transparency: true,
                sidebar_only: true,
            },
            harness_max_heap_mb: Some(4096),
            zoom_factor: 1.6,
            close_action: "tray".to_string(),
            local_plugin_hmr: true,
            ..Default::default()
        };

        let merged = preserve_persisted_fields(stale, &current);

        assert_eq!(merged.proxy_url, current.proxy_url);
        assert!(merged.installed);
        assert_eq!(merged.language, "en-US");
        assert_eq!(merged.port, 4099);
        assert_eq!(merged.backup_retention_count, 50);
        assert_eq!(merged.dsh_pkg_commit.as_deref(), Some("new-commit"));
        assert_eq!(merged.dsh_pkg_tag.as_deref(), Some("new-tag"));
        assert_eq!(merged.harness_max_heap_mb, Some(4096));
        assert_eq!(merged.zoom_factor, 1.6);
        assert_eq!(merged.appearance, current.appearance);
        assert_eq!(merged.close_action, "tray");
        assert!(merged.auto_update, "整对象写入不得覆盖最新的自动更新开关");
        assert!(
            merged.local_plugin_hmr,
            "整对象写入不得覆盖最新的本地插件热重载开关"
        );
    }

    /// 整对象写入不得把「用户选过语言」的标记抹回默认，否则下次启动会把默认值
    /// 当成显式选择下发给核心，英文系统用户被重新刷成中文。
    #[test]
    fn explicit_language_choice_survives_stale_full_writes() {
        let current = Setting {
            language: "en-US".into(),
            language_explicit: true,
            ..Default::default()
        };
        let stale = Setting {
            language: "zh-CN".into(),
            language_explicit: false,
            ..Default::default()
        };
        let merged = preserve_persisted_fields(stale, &current);
        assert!(merged.language_explicit);
        assert_eq!(merged.language, "zh-CN");
    }

    /// 旧版本 store 里没有该字段，反序列化必须落到「未手动选择」。
    #[test]
    fn legacy_settings_without_the_marker_mean_no_explicit_choice() {
        let legacy = serde_json::json!({
            "installed": true,
            "port": 4099,
            "auto_start": true,
            "language": "zh-CN"
        });
        assert!(!setting_from_value(Some(&legacy)).language_explicit);
        assert!(!Setting::default().language_explicit);
    }

    #[test]
    fn wholesale_setting_writes_cannot_override_the_startup_profile() {
        let current = Setting {
            active_profile: "custom".into(),
            ..Default::default()
        };
        let stale = Setting {
            active_profile: "other".into(),
            language: "en-US".into(),
            ..Default::default()
        };
        let merged = preserve_persisted_fields(stale, &current);
        assert_eq!(
            merged.active_profile, "custom",
            "整对象写入不得覆盖精确更新路径刚写入的启动档案"
        );
        assert_eq!(merged.language, "en-US");
    }

    #[test]
    fn stale_setting_writes_cannot_replace_the_latest_active_core() {
        for active_core in [None, Some("app"), Some("local")] {
            for stale_core in [None, Some("app"), Some("local")] {
                let current = Setting {
                    active_core: active_core.map(str::to_owned),
                    ..Default::default()
                };
                let stale = Setting {
                    active_core: stale_core.map(str::to_owned),
                    language: "en-US".into(),
                    ..Default::default()
                };
                let merged = preserve_persisted_fields(stale, &current);
                assert_eq!(merged.active_core.as_deref(), active_core);
                assert_eq!(merged.language, "en-US");
            }
        }
    }

    #[test]
    fn proxy_setting_survives_serialization_and_defaults_for_legacy_settings() {
        let setting = Setting {
            proxy_url: "socks5h://127.0.0.1:1080".to_string(),
            ..Default::default()
        };
        let mut value = serde_json::to_value(&setting).unwrap();
        let restored: Setting = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(restored.proxy_url, "socks5h://127.0.0.1:1080");
        value.as_object_mut().unwrap().remove("proxy_url");
        let legacy: Setting = serde_json::from_value(value).unwrap();
        assert_eq!(legacy.proxy_url, "");
    }

    #[test]
    fn plugin_registry_defaults_normalizes_and_survives_stale_writes() {
        assert_eq!(Setting::default().plugin_registry, None);
        assert_eq!(
            normalize_plugin_registry(" https://registry.npmmirror.com ").as_deref(),
            Some("https://registry.npmmirror.com/")
        );
        for invalid in ["", "not-a-url", "ftp://registry.npmjs.org/", "https://host/x?token=1"] {
            assert_eq!(normalize_plugin_registry(invalid), None, "{invalid}");
        }

        let current = Setting {
            plugin_registry: Some("https://registry.npmmirror.com/".into()),
            ..Default::default()
        };
        let merged = preserve_persisted_fields(
            Setting {
                language: "en-US".into(),
                ..Default::default()
            },
            &current,
        );
        assert_eq!(
            merged.plugin_registry.as_deref(),
            Some("https://registry.npmmirror.com/"),
            "整对象写入不得丢掉刚保存的数据源"
        );
    }

    #[test]
    fn close_action_defaults_for_legacy_settings() {
        let setting: Setting = serde_json::from_value(serde_json::json!({
            "installed": true,
            "port": 4099,
            "auto_start": true,
            "language": "en-US"
        }))
        .expect("legacy setting should deserialize");

        assert_eq!(
            setting.close_action,
            default_close_action(),
            "旧配置缺失 close_action 时应回落默认"
        );
        assert_eq!(setting.port, 4099, "缺失 close_action 不应影响其余字段");
    }

    #[test]
    fn close_action_normalizes_unknown_values() {
        assert_eq!(normalize_close_action("tray"), "tray");
        assert_eq!(normalize_close_action("quit"), "quit");

        for raw in ["", "TRAY", "bogus", "quit ", "tray;drop"] {
            assert_eq!(
                normalize_close_action(raw),
                "tray",
                "非法值 {raw} 应回落默认"
            );
        }

        let setting: Setting = serde_json::from_value(serde_json::json!({
            "installed": true,
            "port": 4099,
            "auto_start": true,
            "language": "en-US",
            "close_action": "bogus"
        }))
        .expect("tampered setting should deserialize");

        assert_eq!(
            normalize_close_action(&setting.close_action),
            "tray",
            "store 中的非法值应在读取路径被归一化"
        );
        assert_eq!(
            setting.port, 4099,
            "非法 close_action 不得触发 Setting 整体回落默认"
        );
    }

    #[test]
    fn close_action_default_is_tray() {
        assert_eq!(
            default_close_action(),
            "tray",
            "新用户默认关闭行为为隐藏到托盘"
        );
        assert_eq!(Setting::default().close_action, "tray");
    }

    #[test]
    fn close_action_round_trip() {
        let setting = Setting {
            close_action: "quit".to_string(),
            ..Default::default()
        };
        let json = serde_json::to_string(&setting).expect("setting should serialize");
        let restored: Setting = serde_json::from_str(&json).expect("setting should deserialize");

        assert_eq!(
            normalize_close_action(&restored.close_action),
            "quit",
            "写入 store 再读回后关闭行为应保持不变"
        );
    }

    #[test]
    fn core_version_normalization_accepts_versions_and_release_tags() {
        assert_eq!(
            super::normalize_core_version("0.3.0-rc.4").as_deref(),
            Some("0.3.0-rc.4")
        );
        assert_eq!(
            super::normalize_core_version("dsh-0.3.0-rc.4-123").as_deref(),
            Some("0.3.0-rc.4")
        );
        assert_eq!(
            super::normalize_core_version("src-0.3.0-rc.1").as_deref(),
            Some("0.3.0-rc.1")
        );
        assert_eq!(super::normalize_core_version("not-a-version"), None);
    }

    #[test]
    fn package_manager_preference_defaults_normalizes_and_survives_legacy_writes() {
        let legacy: Setting = serde_json::from_value(serde_json::json!({
            "installed": true,
            "port": 4099,
            "auto_start": true,
            "language": "en-US"
        }))
        .expect("legacy setting should deserialize");
        assert_eq!(legacy.package_manager, "auto");
        assert_eq!(
            legacy.package_manager_preference(),
            PackageManagerPreference::Auto
        );

        for raw in ["", "AUTO", "yarn", "pnpm ", "npm;drop"] {
            assert_eq!(normalize_package_manager(raw), "auto", "{raw}");
        }
        assert_eq!(normalize_package_manager("npm"), "npm");
        assert_eq!(normalize_package_manager("pnpm"), "pnpm");

        let tampered: Setting = serde_json::from_value(serde_json::json!({
            "installed": true,
            "port": 4099,
            "auto_start": true,
            "language": "en-US",
            "package_manager": "bogus"
        }))
        .expect("tampered setting should deserialize");
        let normalized = setting_from_value(Some(&serde_json::to_value(tampered).unwrap()));
        assert_eq!(normalized.package_manager, "auto");
        assert_eq!(normalized.port, 4099);

        let mut current = Setting::default();
        current.package_manager = "pnpm".to_string();
        let replacement = preserve_persisted_fields(Setting::default(), &current);
        assert_eq!(replacement.package_manager, "pnpm");
    }

}
