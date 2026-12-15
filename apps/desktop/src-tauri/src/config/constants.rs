use std::net::IpAddr;
use std::time::Duration;

/// 旧版独立 Node 运行时的托管目录名（`$AppData/runtime`）。
///
/// 仅用于启动时清理历史安装：dsh 与 pnpm 现在一律以随包 Electron 的 Node 模式
/// 运行，不再下载、安装或解析独立 Node。
pub const LEGACY_NODE_ROOT_DIR: &str = "runtime";

/// 随包 Node.js 运行时版本：同时提供 Node 与 npm CLI，供无环境兜底与插件交接。
pub const NODE_VERSION: &str = "v22.22.0";
/// Node.js 官方下载地址
pub const NODE_BASE_URL: &str = "https://nodejs.org/dist/";
/// Node.js 镜像下载地址（npmmirror，302 重定向至 cdn.npmmirror.com）
pub const NODE_MIRROR_BASE_URL: &str = "https://npmmirror.com/mirrors/node/";
pub const NODE_WIN_X64_SHA256: &str =
    "c97fa376d2becdc8863fcd3ca2dd9a83a9f3468ee7ccf7a6d076ec66a645c77a";
pub const NODE_WIN_ARM64_SHA256: &str =
    "5b44fd410df7b4cd0a1891a05a7b606f8fb7d8786a94997b996a372e82478d7a";
pub const NODE_DARWIN_X64_SHA256: &str =
    "5ea50c9d6dea3dfa3abb66b2656f7a4e1c8cef23432b558d45fb538c7b5dedce";
pub const NODE_DARWIN_ARM64_SHA256: &str =
    "5ed4db0fcf1eaf84d91ad12462631d73bf4576c1377e192d222e48026a902640";
pub const NODE_LINUX_X64_SHA256: &str =
    "c33c39ed9c80deddde77c960d00119918b9e352426fd604ba41638d6526a4744";
pub const NODE_LINUX_ARM64_SHA256: &str =
    "25ba95dfb96871fa2ef977f11f95ea90818c8fa15c0f2110771db08d4ba423be";

/// 打包的 DeepSeek Harness 发行版下载地址（GitHub Release，默认首选源）
pub const DSH_CORE_URL: &str =
    "https://github.com/dsh-tauri/deepseek-harness-pkg/releases/latest/download/";

/// GitHub Release 的代理镜像前缀列表（透传官方 URL，下载内容一致、
/// 仍可做 SHA-256 完整性校验），按实测延迟从低到高排列，官方直连失败时依次兜底。
pub const DSH_MIRROR_PREFIXES: &[&str] = &[
    "https://gh-proxy.com/",
    "https://gh.llkk.cc/",
    "https://ghfast.top/",
    "https://ghproxy.net/",
];

/// 捆绑的 pnpm 版本（与 deepseek-harness-pkg 的 packageManager: pnpm@11.7.0 对齐）
pub const PNPM_VERSION: &str = "11.7.0";
/// pnpm 11.7.0 官方 npm tarball 的 SHA-256；升级版本时必须同步更新。
pub const PNPM_SHA256: &str = "deafa7ec98a1218b6a047289b92fbe2395c1e22d3495bb711653013218ee15ee";

/// pnpm 官方 npm registry tarball 下载地址前缀（纯 JS 发行，全平台同一 URL）
pub const PNPM_BASE_URL: &str = "https://registry.npmjs.org/pnpm/-/";

/// Windows 空白环境使用的免安装 MinGit 版本。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))] // 仅 Windows 的 MinGit 任务与单测使用
pub const MINGIT_VERSION: &str = "2.53.0.2";
/// MinGit x64 官方发行包 SHA-256。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))] // 仅 Windows 的 MinGit 任务与单测使用
pub const MINGIT_X64_SHA256: &str =
    "d4bf83d6a860ccae9af44e508e1e00a39f09db6fa78a9ba5543b94d87ca22a29";
/// MinGit ARM64 官方发行包 SHA-256。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))] // 仅 Windows 的 MinGit 任务与单测使用
pub const MINGIT_ARM64_SHA256: &str =
    "842d50edc6bbcf39693e60a8ebb9dabb89b96b932b63aae12d218522b3e497f3";
/// Git for Windows 官方发行资产地址前缀。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))] // 仅 Windows 的 MinGit 任务与单测使用
pub const MINGIT_BASE_URL: &str =
    "https://github.com/git-for-windows/git/releases/download/v2.53.0.windows.2/";

/// pnpm 镜像下载地址前缀（npmmirror registry，302 重定向至 cdn.npmmirror.com）
pub const PNPM_MIRROR_BASE_URL: &str = "https://registry.npmmirror.com/pnpm/-/";

/// Harness 服务默认监听地址
pub const DSH_HOST: &str = "127.0.0.1";

/// 把 IPv4-mapped IPv6（`::ffff:127.0.0.1`）归一成 IPv4。
///
/// 核心打印启动 URL 前会把这类地址规范化成点分四段，比较与拼 URL 都必须用同一形态。
pub fn canonical_service_host(host: IpAddr) -> IpAddr {
    match host {
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(host),
        IpAddr::V4(_) => host,
    }
}

/// 未指定地址（`0.0.0.0` / `::` / mapped 形式）会监听全部网卡，核心与桌面端都拒绝。
fn is_wildcard_host(host: IpAddr) -> bool {
    match host {
        IpAddr::V4(ip) => ip.is_unspecified(),
        IpAddr::V6(ip) => ip.is_unspecified(),
    }
}

/// 校验用户填写的监听地址：留空 = 默认回环，其余只接受具体的 IPv4/IPv6 字面量。
pub fn parse_service_host(value: &str) -> Result<Option<IpAddr>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let host: IpAddr = value.parse().map_err(|_| {
        "HOST_INVALID: enter one concrete IPv4 or IPv6 address literal, or leave it empty for 127.0.0.1"
            .to_string()
    })?;
    let host = canonical_service_host(host);
    if is_wildcard_host(host) {
        return Err(
            "HOST_INVALID: wildcard addresses are not supported; bind one concrete interface address"
                .to_string(),
        );
    }
    Ok(Some(host))
}

/// 监听地址的持久化/展示形态：空字符串表示默认回环。
pub fn service_host_value(host: Option<IpAddr>) -> String {
    host.map(|host| host.to_string()).unwrap_or_default()
}

/// 解析 URL 里的 host 字面量：`host_str()` 对 IPv6 带方括号，直接 `parse::<IpAddr>()`
/// 会失败，这里先剥掉方括号再按 IP 解析。
pub fn url_ip_host(url: &tauri::Url) -> Option<IpAddr> {
    let host = url.host_str()?;
    host.strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host)
        .parse()
        .ok()
        .map(canonical_service_host)
}

/// 服务地址（IPv6 字面量必须加方括号才能拼进 URL）。
pub fn get_dsh_service_url(host: Option<IpAddr>, port: u16) -> String {
    match host {
        Some(IpAddr::V6(addr)) => format!("http://[{addr}]:{port}"),
        Some(addr) => format!("http://{addr}:{port}"),
        None => format!("http://{DSH_HOST}:{port}"),
    }
}

/// 服务 origin 的 Tauri capability remote URL pattern。
///
/// URLPattern 的 hostname 组件里 `:` 是命名分组前缀，IPv6 字面量必须逐字符转义
/// （`[\:\:1]`），否则 `add_capability` 会 panic；IPv4 原样拼接即可。
pub fn service_origin_pattern(origin: &str) -> String {
    let Some(start) = origin.find('[') else {
        return format!("{origin}/*");
    };
    let Some(end) = origin[start..].find(']').map(|offset| start + offset) else {
        return format!("{origin}/*");
    };
    let host = &origin[start + 1..end];
    format!(
        "{}[{}]{}/*",
        &origin[..start],
        host.replace(':', "\\:"),
        &origin[end + 1..]
    )
}

/// 生产（release）默认端口
pub const DSH_PORT: u16 = 3080;
/// 开发（debug）默认端口：与生产隔离，避免 `pnpm tauri dev` 与已安装桌面端
/// 争用同一个 3080 端口冲突。
pub const DSH_DEV_PORT: u16 = 3081;

/// 官方 Harness 用户数据目录名：release 构建的 `$DSH_HOME` 默认目录（`~/.dsh`，
/// 与官方 node 安装保持一致）。
pub const DSH_HOME_DIR_NAME: &str = ".dsh";
/// 开发（debug）构建的用户数据目录名（`~/.dsh.dev`）：与生产数据目录隔离。
/// 会话、档案、插件与主题等数据各自独立——`pnpm tauri dev` 与已安装桌面端
/// 同时运行时互不干扰，也不会互相污染对方的会话数据。
pub const DSH_HOME_DEV_DIR_NAME: &str = ".dsh.dev";

/// 启动前的目录解析也读取有效构建配置，避免夜间版读写正式版日志和 Store。
pub const APP_IDENTIFIER: &str = env!("DSH_APP_IDENTIFIER");

pub const HARNESS_PID_MARKER_NAMES: [&str; 2] = [".harness.pid", ".harness-nightly.pid"];

/// 开发构建在 AppData 下使用的独立子目录。Node、Harness、pnpm、Git 等可执行
/// 核心不应与 release 共用，否则开发版更新/切换核心会替换正在运行的生产文件。
pub const APP_DATA_DEV_DIR_NAME: &str = "dev";

/// Harness 发行版清单文件名（相对安装根）。安装根、入口相对路径由
/// `resources/manifest.jsonc` 的 `dependencies.dsh` 与 AppData 依赖映射表决定。
pub const DSH_MANIFEST_RELATIVE: &str = "package.json";

/// 解压后落在依赖根里的核心归档文件名。
///
/// 下载与完整性校验用的发行版资产名仍带平台后缀（见 `dsh_pkg_asset_name`），
/// 但落盘一律用这个短名：`dependencies/dsh/<核心>.asar` 下的入口路径已逼近
/// Windows 260 字符上限（issue #1683）。
pub const CORE_ASAR_FILENAME: &str = "core.asar";

/// 开发构建的用户级 shim 根目录名，不与 release 的 CLI 集成目录冲突。
#[cfg_attr(not(windows), allow(dead_code))] // 仅 Windows 的 bin 目录计算使用
pub const CLI_ROOT_DEV_DIR_NAME: &str = "dev-dsh";

/// 简单 Store 持久化
pub const STORE_DAT_FILE: &str = ".store.dat";
/// 开发（debug）构建的 Store 持久化文件名：与生产隔离，避免端口、installed、
/// active_core 等设置跨版本互写（生产默认 3080、开发默认 3081，共用一份
/// store 会让两边端口一路漂移并相互污染状态）。
pub const STORE_DAT_DEV_FILE: &str = ".store.dev.dat";
/// E2E 构建的 Store 持久化文件名：与开发/生产三方隔离。
///
/// 测试跑的是 debug 二进制，若复用 `.store.dev.dat`，用例写入的窗口几何会覆盖
/// 用户正在使用的开发版配置（且 `app_data_dir()` 由 `SHGetKnownFolderPath` 解析，
/// 重定向 `APPDATA`/`USERPROFILE` 环境变量**无法**把它引到 scratch 目录）。
pub const STORE_DAT_TEST_FILE: &str = ".store.test.dat";
pub const E2E_PORT_ENV_VAR: &str = "TAURI_WEBDRIVER_PORT";

/// 下载缓存根的环境变量：覆盖 `<app-data>[/dev]` 这个基础目录。
///
/// 环境（Node/pnpm/Git）与核心都装在该根下。E2E 每次使用全新 scratch home，
/// 若不覆盖就会反复重下；把它指向一个稳定目录即可让首次下载在后续运行中复用。
pub const DOWNLOAD_CACHE_ENV_VAR: &str = "DSH_DOWNLOAD_CACHE_DIR";

pub const STORE_SETTING_KEY: &str = "setting";
/// Store 中曾经记录主窗口几何（位置/大小/最大化）的键。
///
/// 几何已改由 tauri-plugin-window-state 保存（issue #1383），此键仅用于一次性迁移历史记录。
pub const STORE_WINDOW_STATE_KEY: &str = "window_state";
/// Store 中记录「已下载、等待安装」的桌面端安装包路径的键。
/// 刻意独立于 `setting` 键：`Setting` 会被前端整对象写回，该运行期标记
/// 必须由 Rust 精确读写（见 service::update::pending）。
pub const STORE_PENDING_INSTALLER_KEY: &str = "desktop_pending_installer";
/// Store 中记录「风险机型的原生透明已做过一次性关闭」的键。
/// 与 [`STORE_PENDING_INSTALLER_KEY`] 同理独立于 `setting`：`Setting` 会被前端整对象
/// 写回，一次性迁移标记必须由 Rust 独占读写，否则用户显式重新开启后会被反复关掉。
pub const STORE_NATIVE_TRANSPARENCY_MIGRATION_KEY: &str = "native_transparency_migration";

/// 代理连通性测试的探测目标：更新检查实际依赖的 GitHub 发布源。
///
/// 走 `github.com` 而非 `api.github.com`，不受未认证 API 限流约束；该地址可达即代表
/// 下载与更新检查这条出网链路可用。
pub const PROXY_TEST_URL: &str = "https://github.com/hairyf/deepseek-harness-desktop/releases.atom";

/// 代理连通性测试的整体请求截止时间（reqwest `.timeout()`：从开始建连到响应头读完）。
///
/// 比更新检查的 5s 宽松：手动点击的测试允许慢代理建连，也不至于让用户干等。
pub const PROXY_TEST_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::{
        DSH_HOST, get_dsh_service_url, parse_service_host, service_host_value,
        service_origin_pattern,
    };
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    #[test]
    fn service_url_preserves_loopback_origin_and_entire_port_range() {
        for (port, expected) in [
            (0, "http://127.0.0.1:0"),
            (3080, "http://127.0.0.1:3080"),
            (3081, "http://127.0.0.1:3081"),
            (65535, "http://127.0.0.1:65535"),
        ] {
            assert_eq!(get_dsh_service_url(None, port), expected);
        }
    }

    #[test]
    fn service_url_brackets_ipv6_literals() {
        assert_eq!(
            get_dsh_service_url(Some(IpAddr::V6(Ipv6Addr::LOCALHOST)), 3080),
            "http://[::1]:3080"
        );
        assert_eq!(
            get_dsh_service_url(Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))), 4000),
            "http://192.168.1.20:4000"
        );
    }

    #[test]
    fn capability_patterns_escape_ipv6_colons() {
        assert_eq!(
            service_origin_pattern("http://127.0.0.1:3080"),
            "http://127.0.0.1:3080/*"
        );
        assert_eq!(
            service_origin_pattern("http://192.168.1.20:4000"),
            "http://192.168.1.20:4000/*"
        );
        // URLPattern 把未转义的 `:` 当命名分组；IPv6 主机必须写成 `[\:\:1]`。
        assert_eq!(
            service_origin_pattern("http://[::1]:3080"),
            "http://[\\:\\:1]:3080/*"
        );
    }

    #[test]
    fn host_validation_accepts_concrete_literals_and_rejects_wildcards() {
        assert_eq!(parse_service_host(""), Ok(None));
        assert_eq!(parse_service_host("   "), Ok(None));
        assert_eq!(
            parse_service_host(" 127.0.0.1 "),
            Ok(Some(IpAddr::V4(Ipv4Addr::LOCALHOST)))
        );
        assert_eq!(
            parse_service_host("192.168.1.20"),
            Ok(Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))))
        );
        assert_eq!(
            parse_service_host("::1"),
            Ok(Some(IpAddr::V6(Ipv6Addr::LOCALHOST)))
        );
        // 核心会把 IPv4-mapped IPv6 归一成点分四段，桌面端必须与打印出的 URL 同形态。
        assert_eq!(
            parse_service_host("::ffff:127.0.0.1"),
            Ok(Some(IpAddr::V4(Ipv4Addr::LOCALHOST)))
        );
        for invalid in ["0.0.0.0", "::", "::ffff:0.0.0.0", "localhost", "example.com", "1.2.3", "[::1]"] {
            assert!(parse_service_host(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn host_values_round_trip_between_store_and_url() {
        let host = parse_service_host("192.168.1.20").unwrap();
        assert_eq!(service_host_value(host), "192.168.1.20");
        assert_eq!(service_host_value(None), "");
        assert_eq!(DSH_HOST, "127.0.0.1");
    }
}
