//! 浏览器/文件管理器唤起、日志捕获与健康检测。
//!
//! 对外部系统组件的交互：在系统浏览器打开链接、在文件管理器定位/打开目录与
//! 数据目录、复制服务地址到剪贴板；前端与后端日志的透传/读取/清空；以及通过
//! Rust 代理的服务健康检查与运行时环境诊断信息。

use crate::config;
use crate::logger;
use crate::service::{core, plugin, profile};
use crate::AppHandle;
use tauri::Manager;

/// 健康检查（通过 Rust 代理，避免 WebView CORS 问题）
#[tauri::command]
pub async fn proxy_health_check(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<crate::service::workflow::HealthCheck, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        let (host, port) = (
            crate::service::workflow::instances::host(&app_handle),
            crate::service::workflow::instances::port(&app_handle),
        );
        crate::service::workflow::proxy_health_check(host, port).await
    })
    .await
}

/// 就绪提交窗口的 ownership 复核：只读后端进程槽位与启动守卫，不发 HTTP。
///
/// 失败时返回与探测路径同一条 `HARNESS_NOT_OWNED` 信号，错误页据此识别进程退出。
#[tauri::command]
pub fn harness_ownership(
    app_handle: AppHandle,
    window: crate::Window,
) -> Result<(), String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope_sync(
        profile,
        crate::service::workflow::recheck_ownership,
    )
}

/// 运行时/版本/诊断信息（侧边栏展示）
#[tauri::command]
pub async fn get_runtime_info(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<config::RuntimeInfo, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        let (host, port) = (
            crate::service::workflow::instances::host(&app_handle),
            crate::service::workflow::instances::port(&app_handle),
        );
        let mut info = config::runtime_info(&app_handle, host, port);
        info.dsh_version = core::active_version(&app_handle).or(info.dsh_version);
        Ok(info)
    })
    .await
}

/// 在系统浏览器中打开带当前有效登录令牌的 Harness 界面
#[tauri::command]
pub async fn open_in_browser(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<(), String> {
    ensure_local_login_document(&app_handle, window.label())?;
    let url = crate::service::workflow::auth::login_url(&app_handle, window.label())?;
    let client = app_handle.state::<tauri_runtime_electron::ElectronClient>();
    tauri_runtime_electron::open_external(client.inner(), &url).await
}

/// 把当前有效的 Harness 登录链接复制到剪贴板，令牌不经过页面脚本
#[tauri::command]
pub async fn copy_login_link(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<(), String> {
    copy_login_link_for_window(&app_handle, window.label()).await
}

fn local_document_allowed(remote: bool) -> Result<(), String> {
    if remote {
        return Err(
            "LOGIN_LINK_LOCAL_ONLY: the login link belongs to the local desktop document".into(),
        );
    }
    Ok(())
}

fn ensure_local_login_document<R: tauri::Runtime>(
    app_handle: &crate::AppHandle<R>,
    window_label: &str,
) -> Result<(), String> {
    local_document_allowed(
        crate::desktop::window::remote_shell_state(app_handle, window_label).is_some(),
    )
}

pub(crate) async fn copy_login_link_for_window<R: tauri::Runtime>(
    app_handle: &crate::AppHandle<R>,
    window_label: &str,
) -> Result<(), String> {
    ensure_local_login_document(app_handle, window_label)?;
    let url = crate::service::workflow::auth::login_url(app_handle, window_label)?;
    crate::bridge::clipboard::write_protected_clipboard_text(url).await
}

/// 复制 Harness 服务地址到剪贴板
///
/// 走 `bridge::clipboard::write_clipboard_text`（惰性短期 `arboard` 句柄），规避
/// Linux Wayland 合成器不支持 data-control 时 `tauri-plugin-clipboard-manager`
/// 单例剪贴板导致的崩溃/挂死（同「复制日志」）。
#[tauri::command]
pub async fn copy_service_url(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<(), String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        let url = config::get_dsh_service_url(
            crate::service::workflow::instances::host(&app_handle),
            crate::service::workflow::instances::port(&app_handle),
        );
        crate::bridge::write_clipboard_text(url).await
    })
    .await
}


/// 「打开方式」受理成功后让出桌面前台（issue #1346）。
///
/// 目标程序由 Core 按目录所属应用拉起，壳只负责让位。Windows 不允许非前台进程
/// 激活自己没有创建的窗口，页内 detached spawn 拉起来的窗口因此落在 DSH 后面；
/// 这里改由 Electron 主进程的 `shell` 重新交接一次同一目录，激活走的是与双击
/// 一致的系统路径。只有 Core 受理成功才会调到本命令，失败时页面保留窗口与错误。
///
/// 只接受壳内嵌的本地 Harness guest（label 形如 `harness-N`）：远程窗口的
/// webview label 与所属窗口同名，注入脚本在远端也没有可调的 IPC。
#[tauri::command]
pub async fn open_in_app(
    webview: crate::Webview,
    app_handle: AppHandle,
    path: Option<String>,
) -> Result<(), String> {
    if !webview.label().starts_with("harness-") {
        return Err(format!("OPEN_IN_APP_REJECTED: {}", webview.label()));
    }
    if let Some(path) = path {
        let client = app_handle.state::<tauri_runtime_electron::ElectronClient>();
        tauri_runtime_electron::open_path(client.inner(), &path).await?;
    }
    webview
        .window()
        .minimize()
        .map_err(|error| format!("OPEN_IN_APP_MINIMIZE_FAILED: {error}"))
}

/// 在系统文件管理器中定位指定文件（Session 日志下载完成后的"在文件夹中显示"）
#[tauri::command]
pub fn reveal_in_folder(app_handle: AppHandle, path: String) -> Result<(), String> {
    // 安全边界：只允许定位允许根目录（下载目录/数据目录/$DSH_HOME）内的文件，
    // 防止第三方插件通过 IPC 驱动宿主打开任意路径。
    if !crate::bridge::guard::is_allowed_path(&app_handle, std::path::Path::new(&path)) {
        return Err(format!("REVEAL_PATH_REJECTED: {path}"));
    }
    tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|e| format!("REVEAL_FAILED: {e}"))
}

/// 在系统文件管理器中打开指定目录（核心版本「打开目录」按钮；目录用 open 而非
/// reveal——reveal 是定位父目录，open 是直接打开该目录本身）。
#[tauri::command]
pub fn open_dir(app_handle: AppHandle, path: String) -> Result<(), String> {
    // 安全边界同 reveal_in_folder：仅允许打开允许根目录内的目录
    if !crate::bridge::guard::is_allowed_path(&app_handle, std::path::Path::new(&path)) {
        return Err(format!("OPEN_DIR_REJECTED: {path}"));
    }
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| format!("OPEN_DIR_FAILED: {e}"))
}

/// 在系统文件管理器中打开数据目录（官方 $DSH_HOME，即 ~/.dsh）
#[tauri::command]
pub async fn reveal_data_dir(app_handle: AppHandle) -> Result<(), String> {
    let dsh_home = config::get_dsh_data_path(&app_handle);
    // 目录可能尚未创建（全新安装），先建好再打开，避免资源管理器报路径不存在
    std::fs::create_dir_all(&dsh_home).map_err(|e| e.to_string())?;
    tauri_plugin_opener::open_path(&dsh_home, None::<&str>).map_err(|e| e.to_string())
}

/// 前端日志透传：前端 `console.*` 劫持经此命令落盘到 `desktop.frontdesk.log`
/// （与持有后端 + `dsh` target 的 `desktop.log` 分离），见 `logger/mod.rs`。
#[tauri::command]
pub fn log_frontend(level: String, target: String, message: String) {
    let lvl = logger::FrontendLevel::from_str(&level);
    logger::log_frontend(lvl, &target, &message);
}

/// 按字节上限取 `s` 的尾部，并在裁剪起点回退到 UTF-8 字符边界。
///
/// 日志必然包含中文/ANSI 等多字节字符，直接用
/// `&s[s.len() - max_bytes..]` 在起点落在字符中间时会 panic
/// （`byte index ... is not a char boundary`），此实现保证安全。
#[cfg(test)]
fn tail_bytes(s: &str, max_bytes: usize) -> &str {
    let start = s.len().saturating_sub(max_bytes);
    let mut i = start;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    &s[i..]
}

fn read_file_tail_bytes(path: &std::path::Path, max_bytes: usize) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error.to_string()),
    };
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let max_u64 = max_bytes as u64;
    if len > max_u64 {
        file.seek(SeekFrom::End(-(max_u64 as i64)))
            .map_err(|e| e.to_string())?;
    }
    let mut buf = Vec::with_capacity(len.min(max_u64) as usize);
    file.take(max_u64)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    let mut start = 0;
    while start < buf.len() && (buf[start] & 0b1100_0000) == 0b1000_0000 {
        start += 1;
    }
    Ok(String::from_utf8_lossy(&buf[start..]).into_owned())
}

#[tauri::command]
pub async fn read_service_logs(
    window: crate::Window,
    app_handle: AppHandle,
    max_bytes: Option<usize>,
) -> Result<String, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    let log_path = crate::service::workflow::instances::scope(profile, async {
        config::get_service_log_path(&app_handle)
    })
    .await;
    let max_bytes = max_bytes.unwrap_or(64 * 1024);
    tauri::async_runtime::spawn_blocking(move || read_file_tail_bytes(&log_path, max_bytes))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clear_service_logs(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<(), String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    let log_path = crate::service::workflow::instances::scope(profile, async {
        config::get_service_log_path(&app_handle)
    })
    .await;
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::write(&log_path, "").map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 拼装「复制日志」的环境信息段（纯函数，便于单测锁定报障格式）。
///
/// 报障时最常缺的就是「当前档案」与「装了哪些插件、什么版本」：插件问题几乎都
/// 与档案内的插件组合相关，没有这两项只能反复向用户追问。因此这里在原有的
/// app/dsh/node/os 之外补 `profile` 与 `plugins` 两块。
///
/// `dsh_version` 缺失（核心未安装）时整行省略：`dsh: -` 会让用户误以为核心在
/// 但版本不明。插件为 0 时只留 `plugins: 0 installed` 一行：计数本身已说明没有插件，
/// 再补 `(none)` 反而与「读取失败」一样无法区分，徒增噪音。
fn format_env_info(
    app_version: &str,
    dsh_version: Option<&str>,
    node_version: &str,
    os: &str,
    arch: &str,
    profile: &str,
    plugins: &[String],
) -> String {
    let mut lines = vec![format!("app: {app_version}")];
    if let Some(version) = dsh_version {
        lines.push(format!("dsh: {version}"));
    }
    lines.push(format!("node: {node_version}"));
    lines.push(format!("os: {os} ({arch})"));
    lines.push(format!("profile: {profile}"));
    lines.push(format!("plugins: {} installed", plugins.len()));
    lines.extend(plugins.iter().map(|p| format!("  - {p}")));
    lines.join("\n")
}

#[tauri::command]
pub async fn read_run_logs(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<String, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
    const MAX_LINES: usize = 100;
    // 前端日志量大，复制的行数减半（避免粘贴内容过长）；后端仍取满 MAX_LINES
    const FRONTEND_MAX_LINES: usize = MAX_LINES / 2;

    let base = config::get_base_dir(&app_handle);
    let service = config::get_service_log_path(&app_handle);
    let desktop = base.join("logs").join("desktop.log");
    let frontend = base.join("logs").join("desktop.frontdesk.log");

    // 环境信息：桌面端应用版本、dsh 发行版本、Node 版本、系统平台/架构，以及当前
    // 档案名与已安装插件列表，便于报障时快速定位环境差异。
    // 插件名取 npm 包名（profile `dependencies` 的依赖键），与 `dsh plugin <cmd> <id>`
    // 及插件面板一致；版本解析不出时只留包名，避免出现读起来像被截断的 `name@`。
    let dsh_version =
        core::active_version(&app_handle).or_else(|| config::get_dsh_version(&app_handle));
    let mut plugins = plugin::watch::list(&app_handle);
    // 稳定排序：插件面板按加载顺序展示，报障块按包名字典序，便于两次日志对比差异。
    // 必须在拼上 `@version` 之前排，否则 `foo@1` 会排到 `foo-bar@1` 之后。
    plugins.sort_by(|a, b| a.id.cmp(&b.id));
    let plugin_lines: Vec<String> = plugins
        .iter()
        .map(|p| {
            if p.version.is_empty() {
                p.id.clone()
            } else {
                format!("{}@{}", p.id, p.version)
            }
        })
        .collect();
    let app_version = app_handle.package_info().version.to_string();
    let env_text = format_env_info(
        &app_version,
        dsh_version.as_deref(),
        &config::get_active_node_version(&app_handle),
        std::env::consts::OS,
        std::env::consts::ARCH,
        &profile::active_profile(&app_handle),
        &plugin_lines,
    );

    let service_text = read_tail(&service, MAX_LINES, false);
    let frontend_text = read_tail(&frontend, FRONTEND_MAX_LINES, false);
    let backend_text = read_tail(&desktop, MAX_LINES, true);

    Ok(format!(
        "### 环境信息\n\n{}\n\n### 服务日志\n\n```\n{}\n```\n\n### 前台日志\n\n```\n{}\n```\n\n### 后台日志\n\n```\n{}\n```",
        env_text,
        service_text.trim_end(),
        frontend_text.trim_end(),
        backend_text.trim_end()
    ))
 }).await
}

fn read_tail(path: &std::path::Path, max_lines: usize, filter_frontend: bool) -> String {
    if !path.exists() {
        return String::new();
    }
    let content = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = content
        .lines()
        .filter(|line| !filter_frontend || !is_frontend_log_line(line))
        .collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

fn is_frontend_log_line(line: &str) -> bool {
    const MARKERS: [&str; 5] = [
        "TRACE frontend:",
        "DEBUG frontend:",
        "INFO frontend:",
        "WARN frontend:",
        "ERROR frontend:",
    ];
    let trimmed = line.trim_start();
    MARKERS.iter().any(|marker| trimmed.contains(marker))
}

/// 在系统浏览器中打开任意 http(s) 链接（更新说明 / 关于对话框仓库链接等）。
///
/// 交接前台发生在交给系统之前：浏览器被拉起时前台处置权已在它手上，窗口才会真的
/// 顶到最前，而不是被壳窗口挡住（issue #1462）。
#[tauri::command]
pub async fn open_external_url(app_handle: AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!("EXTERNAL_URL_INVALID: {url}"));
    }
    let client = app_handle.state::<tauri_runtime_electron::ElectronClient>();
    tauri_runtime_electron::open_external(client.inner(), &url).await
}

#[cfg(test)]
mod tests {
    use super::{
        copy_login_link_for_window, ensure_local_login_document, format_env_info,
        is_frontend_log_line, local_document_allowed, tail_bytes,
    };
    use crate::desktop::window::{RemoteShellState, set_remote_shell};

    #[test]
    fn login_link_command_rejects_remote_documents() {
        assert!(local_document_allowed(false).is_ok());
        assert!(
            local_document_allowed(true)
                .unwrap_err()
                .starts_with("LOGIN_LINK_LOCAL_ONLY")
        );
    }

    #[tokio::test]
    async fn login_link_delivery_rejects_remote_document_windows() {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let handle = app.handle().clone();
        assert!(ensure_local_login_document(&handle, "main").is_ok());
        set_remote_shell(
            &handle,
            "main",
            Some(RemoteShellState {
                machine_id: "remote-machine".into(),
                trusted_origin: "http://127.0.0.1:4100".into(),
            }),
        );
        assert!(
            ensure_local_login_document(&handle, "main")
                .unwrap_err()
                .starts_with("LOGIN_LINK_LOCAL_ONLY")
        );
        assert!(
            copy_login_link_for_window(&handle, "main")
                .await
                .unwrap_err()
                .starts_with("LOGIN_LINK_LOCAL_ONLY")
        );
        set_remote_shell(&handle, "main", None);
        assert!(ensure_local_login_document(&handle, "main").is_ok());
    }

    #[test]
    fn log_tail_filters_frontend_before_selecting_last_lines() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("dsh-shell-log-tail-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("desktop.log");
        std::fs::write(
            &path,
            "INFO dsh: first\r\nINFO frontend: noisy\r\nWARN dsh: 中文\nINFO frontend: last\n",
        )
        .unwrap();
        assert_eq!(
            super::read_tail(&path, 2, true),
            "INFO dsh: first\nWARN dsh: 中文"
        );
        assert_eq!(
            super::read_tail(&path, 2, false),
            "WARN dsh: 中文\nINFO frontend: last"
        );
        assert_eq!(super::read_tail(&path, 0, true), "");
        assert_eq!(super::read_tail(&root.join("missing"), 100, false), "");
        assert_eq!(super::read_tail(&root, 100, true), "");
        std::fs::write(&path, [0xff]).unwrap();
        assert_eq!(super::read_tail(&path, 100, false), "");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn env_info_carries_profile_and_plugins() {
        let text = format_env_info(
            "0.19.0",
            Some("0.1.7-rc.2"),
            "24.19.0",
            "windows",
            "x86_64",
            "web",
            &[
                "dshmarket@0.22.1".to_string(),
                "@scope/tool@1.2.3".to_string(),
            ],
        );
        assert_eq!(
            text,
            "app: 0.19.0\ndsh: 0.1.7-rc.2\nnode: 24.19.0\nos: windows (x86_64)\nprofile: web\nplugins: 2 installed\n  - dshmarket@0.22.1\n  - @scope/tool@1.2.3"
        );
    }

    #[test]
    fn env_info_omits_dsh_line_when_version_unknown() {
        let text = format_env_info("0.19.0", None, "24.19.0", "linux", "aarch64", "tauri", &[]);
        assert_eq!(
            text,
            "app: 0.19.0\nnode: 24.19.0\nos: linux (aarch64)\nprofile: tauri\nplugins: 0 installed"
        );
        assert!(!text.contains("dsh:"));
    }

    #[test]
    fn env_info_empty_plugin_list_is_just_a_count() {
        let text = format_env_info(
            "1.0.0",
            Some("0.1.7"),
            "22.19.0",
            "macos",
            "aarch64",
            "web",
            &[],
        );
        // 计数行自身已表达「没有插件」，不再补 `(none)` 之类的占位行
        assert!(text.ends_with("plugins: 0 installed"));
        assert!(!text.contains("(none)"));
    }

    #[test]
    fn env_info_keeps_plugin_without_version_readable() {
        // 版本解析失败时只留包名，不能出现 `name@` 这种看起来被截断的形态
        let text = format_env_info(
            "1.0.0",
            Some("0.1.7"),
            "22.19.0",
            "windows",
            "x86_64",
            "web",
            &["dsh-broken".to_string()],
        );
        assert!(text.contains("plugins: 1"));
        assert!(text.contains("dsh-broken"));
        assert!(!text.contains("dsh-broken@"));
    }

    #[test]
    fn frontend_line_detected() {
        // tracing 文件层（desktop.log）与前端独立文件（desktop.frontdesk.log）两种时间戳格式都应命中
        assert!(is_frontend_log_line(
            "2024-06-01 12:00:00.123Z INFO frontend: [tag] message"
        ));
        assert!(is_frontend_log_line(
            "[2024-06-01 12:00:00.123Z] INFO frontend: message"
        ));
        assert!(is_frontend_log_line(
            "2024-06-01 12:00:00.123Z WARN frontend: something"
        ));
        assert!(is_frontend_log_line(
            "2024-06-01 12:00:00.123Z ERROR frontend: boom"
        ));
    }

    #[test]
    fn backend_line_not_detected() {
        // 后端（dsh 等 target）不应误判为前端；消息正文里出现 "frontend" 也不应命中
        assert!(!is_frontend_log_line(
            "2024-06-01 12:00:00.123Z INFO dsh: starting server"
        ));
        assert!(!is_frontend_log_line(
            "[2024-06-01 12:00:00.123Z] INFO dsh: emit to frontend: 3"
        ));
        assert!(!is_frontend_log_line(
            "2024-06-01 12:00:00.123Z DEBUG reqwest: GET /ping"
        ));
    }

    #[test]
    fn frontend_level_padding_and_extra_spaces() {
        // 级别可能带前导空格（`{:>5}` 或 tracing 层多空格），frontend 目标仍应命中
        assert!(is_frontend_log_line(
            "2024-06-01 12:00:00.123Z  INFO frontend: padded"
        ));
    }

    #[test]
    fn tail_bytes_keeps_ascii_within_limit() {
        assert_eq!(tail_bytes("hello world", 5), "world");
        // 起点已落在字符边界时原样截取
        assert_eq!(tail_bytes("abc", 2), "bc");
    }

    #[test]
    fn tail_bytes_advances_to_char_boundary() {
        // 截取起点落在 3 字节中文中间 → 回退到字符边界，不 panic 且结果 ≤ max_bytes
        assert_eq!(tail_bytes("中a", 2), "a");
        // 4 字节 emoji 同理（非边界前缀字节会连续回退）
        assert_eq!(tail_bytes("😀x", 3), "x");
        // 多字节 + 超限，回退后长度仍不超过 max_bytes
        assert_eq!(tail_bytes("中文abc", 3), "abc");
    }

    #[test]
    fn tail_bytes_shorter_than_limit_returns_whole() {
        assert_eq!(tail_bytes("中文", 10), "中文");
        assert_eq!(tail_bytes("", 10), "");
    }
}
