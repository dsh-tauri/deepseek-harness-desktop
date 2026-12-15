use crate::{service::workflow::instances, AppHandle};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::Manager;

const REMOTE_CORE_READ_TIMEOUT_SECS: u64 = 60;
const REMOTE_PLUGIN_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
const REMOTE_PLUGIN_POLL_INTERVAL: Duration = Duration::from_millis(250);

const REMOTE_ENDPOINTS: &[&str] = &[
    "GET /api/tauri/remote/machines",
    "POST /api/tauri/remote/machines",
    "DELETE /api/tauri/remote/machines",
    "POST /api/tauri/remote/machines/connect",
    "POST /api/tauri/remote/machines/disconnect",
    "GET /api/tauri/remote/machines/events",
    "POST /api/tauri/remote/machines/install",
    "POST /api/tauri/remote/machines/restart",
    "POST /api/tauri/remote/machines/test",
    "GET /api/tauri/remote/core/current",
    "GET /api/tauri/remote/core/instance",
    "GET /api/tauri/remote/core/profiles",
    "GET /api/tauri/remote/core/tasks/events",
    "GET /api/tauri/remote/core/versions",
    "POST /api/tauri/remote/core/install",
    "GET /api/tauri/remote/session/role",
    "GET /api/tauri/remote/settings",
    "POST /api/tauri/remote/settings",
    "POST /api/tauri/remote/sync/apply",
    "GET /api/tauri/remote/sync/preview",
];

fn remote_method(method: &str) -> Result<(reqwest::Method, &str), String> {
    if !REMOTE_ENDPOINTS.contains(&method) {
        return Err(format!("REMOTE_METHOD_INVALID: {method}"));
    }
    let (verb, path) = method
        .split_once(' ')
        .ok_or_else(|| format!("REMOTE_METHOD_INVALID: {method}"))?;
    let verb = verb
        .parse()
        .map_err(|_| format!("REMOTE_METHOD_INVALID: {method}"))?;
    Ok((verb, path))
}

fn remote_timeout(method: &reqwest::Method, path: &str) -> Duration {
    if path == "/ds-harness-remote/mode.set" {
        return Duration::from_secs(60);
    }
    if path.starts_with("/ds-harness-remote/") {
        return Duration::from_secs(10);
    }
    if method == reqwest::Method::GET
        && matches!(
            path,
            "/api/tauri/remote/core/current" | "/api/tauri/remote/core/versions"
            | "/api/tauri/remote/core/instance"
        )
    {
        Duration::from_secs(REMOTE_CORE_READ_TIMEOUT_SECS)
    } else if method == reqwest::Method::GET {
        Duration::from_secs(10)
    } else if path == "/api/tauri/remote/core/install" {
        // 下载在插件侧异步执行，这里只等受理，超时不该把已经开始的下载判成失败。
        Duration::from_secs(30)
    } else {
        Duration::from_secs(600)
    }
}

fn machine_tunnel_url(machines: &Value, machine_id: &str) -> Result<tauri::Url, String> {
    // 与机器列表同口径：ssh config 里发现的机器（discovered）同样可连接。issue #1488
    let machine = ["items", "discovered"]
        .into_iter()
        .filter_map(|list| machines.get(list).and_then(Value::as_array))
        .flatten()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(machine_id))
        .ok_or_else(|| "REMOTE_MACHINE_NOT_FOUND".to_string())?;
    if machine.get("state").and_then(Value::as_str) != Some("connected") {
        return Err("REMOTE_MACHINE_NOT_CONNECTED".into());
    }
    let url = machine.get("tunnelBaseUrl").and_then(Value::as_str)
        .ok_or_else(|| "REMOTE_MACHINE_NOT_CONNECTED".to_string())?;
    validate_loopback_http_url(url)
}

#[cfg(test)]
async fn remote_request(
    port: u16,
    method: reqwest::Method,
    path: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    remote_request_authenticated(None, port, method, path, payload, None).await
}

fn remote_http_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| format!("REMOTE_REQUEST_FAILED: {error}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

async fn remote_request_authenticated(
    host: Option<std::net::IpAddr>,
    port: u16,
    method: reqwest::Method,
    path: &str,
    payload: Option<Value>,
    cookie: Option<&str>,
) -> Result<Value, String> {
    let is_get = method == reqwest::Method::GET;
    let timeout = remote_timeout(&method, path);
    let client = remote_http_client()?;
    let mut request = client
        .request(
            method,
            format!("{}{path}", crate::config::get_dsh_service_url(host, port)),
        )
        .timeout(timeout);
    if let Some(cookie) = cookie {
        request = request.header(reqwest::header::COOKIE, cookie);
    }
    if let Some(payload) = payload.filter(|value| !value.is_null()) {
        if is_get {
            let params = payload.as_object().ok_or_else(|| {
                "REMOTE_PAYLOAD_INVALID: GET payload must be a query object".to_string()
            })?;
            let mut query = Vec::new();
            for (key, value) in params {
                let value = match value {
                    Value::Null => continue,
                    Value::String(value) => value.clone(),
                    Value::Bool(_) | Value::Number(_) => value.to_string(),
                    _ => {
                        return Err(format!(
                            "REMOTE_PAYLOAD_INVALID: query parameter {key} must be primitive"
                        ));
                    }
                };
                query.push((key, value));
            }
            request = request.query(&query);
        } else {
            request = request.json(&payload);
        }
    }
    let response = request
        .send()
        .await
        .map_err(|error| format!("REMOTE_REQUEST_FAILED: {error}"))?;
    let status = response.status();
    if matches!(status.as_u16(), 404 | 405) {
        return Err(format!("REMOTE_API_MISSING: {}", status.as_u16()));
    }
    let body = response
        .bytes()
        .await
        .map_err(|error| format!("REMOTE_REQUEST_FAILED: {error}"))?;
    let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if !status.is_success() {
        let message = value
            .get("error")
            .and_then(Value::as_str)
            .or_else(|| value.get("message").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        return Err(format!("REMOTE_REQUEST_FAILED: {message}"));
    }
    Ok(value)
}

#[tauri::command]
pub async fn remote(
    window: crate::Window,
    app_handle: AppHandle,
    method: String,
    payload: Option<Value>,
) -> Result<Value, String> {
    let (method, path) = remote_method(&method)?;
    let service = remote_service(&app_handle, window.label()).await?;
    remote_request_authenticated(service.host, service.port, method, path, payload, Some(&service.cookie)).await
}

struct RemoteService {
    profile: String,
    host: Option<std::net::IpAddr>,
    port: u16,
    cookie: String,
}

async fn remote_service(app_handle: &AppHandle, label: &str) -> Result<RemoteService, String> {
    let profile = instances::window_profile(app_handle, label);
    let (host, port) = instances::scope_sync(profile.clone(), || {
        (instances::host(app_handle), instances::port(app_handle))
    });
    let authenticated = instances::scope(profile.clone(),
        crate::service::workflow::auth::authenticated_host(app_handle, port),
    ).await?;
    let client = app_handle.state::<tauri_runtime_electron::ElectronClient>();
    let cookie = authenticated.cookie_header(client.inner()).await.map_err(|error| format!("REMOTE_AUTH_FAILED: {error}"))?;
    Ok(RemoteService { profile, host, port, cookie })
}

fn active_device(status: &Value) -> Option<&str> {
    if status["mode"] != "remote" {
        return None;
    }
    [&status["target"]["deviceId"], &status["connectedTargetDeviceId"]]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|id| !id.trim().is_empty())
}

fn remote_plugin_retryable(error: &str) -> bool {
    error.starts_with("REMOTE_API_MISSING:")
        || error.starts_with("REMOTE_REQUEST_FAILED:")
        || error.starts_with("REMOTE_AUTH_FAILED:")
        || error.starts_with("HARNESS_NOT_READY")
        || error.starts_with("HARNESS_NOT_OWNED")
        || error.starts_with("HARNESS_AUTH_")
        || error == "REMOTE_CONTROL_FAILED"
}

#[derive(serde::Serialize, Debug, PartialEq)]
pub struct RemoteDevice {
    name: String,
    id: String,
    online: bool,
}

fn device_rows(status: &Value, devices: &Value) -> Vec<RemoteDevice> {
    let mut seen = std::collections::HashSet::new();
    devices.as_array().into_iter().flatten().filter_map(|row| {
        let id = row["deviceId"].as_str()?;
        let name = row["name"].as_str()?.trim();
        if id.trim().is_empty() || matches!(id, "." | "..") || name.is_empty()
            || status["deviceId"] == id || status["host"]["deviceId"] == id || !seen.insert(id) {
            return None;
        }
        Some(RemoteDevice { name: name.into(), id: id.into(), online: row["online"] == true })
    }).collect()
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirectory {
    scope: String,
    active_id: Option<String>,
    devices: Vec<RemoteDevice>,
}

impl RemoteService {
    async fn device_control(&self, method: &str, payload: Value) -> Result<Value, String> {
        let request = json!({"type":"client-request", "rpcId":method, "method":method, "payload":payload});
        let mut response = remote_request_authenticated(
            self.host, self.port, reqwest::Method::POST, &format!("/ds-harness-remote/{method}"), Some(request), Some(&self.cookie),
        ).await?;
        if response["type"] != "server-response" || response["rpcId"] != method || response["result"]["ok"] != true {
            return Err("REMOTE_CONTROL_FAILED".into());
        }
        Ok(response["result"]["value"].take())
    }

    async fn directory(&self, list: bool) -> Result<Option<RemoteDirectory>, String> {
        use sha2::{Digest, Sha256};

        let auth = self.device_control("client.authorization.status", json!({})).await?;
        match auth["hasCredentials"].as_bool() {
            Some(false) => return Ok(None),
            Some(true) => (),
            None => return Err("REMOTE_CONTROL_FAILED".into()),
        }
        let status = self.device_control("status", json!({})).await?;
        if status["clientAuthRequired"] == true || status["host"]["accountRequired"] == true {
            return Ok(None);
        }
        if !matches!(status["mode"].as_str(), Some("local" | "remote")) {
            return Err("REMOTE_CONTROL_FAILED".into());
        }
        let identity = json!([self.profile, status["serverUrl"], status["deviceId"], status["host"]["account"]]);
        let scope = format!("{:x}", Sha256::digest(identity.to_string()));
        let active_id = active_device(&status).map(str::to_owned);
        let devices = if list {
            device_rows(&status, &self.device_control("devices", json!({})).await?)
        } else {
            vec![]
        };
        Ok(Some(RemoteDirectory { scope, active_id, devices }))
    }

    async fn set_mode(&self, directory: &RemoteDirectory, scope: &str, device_id: Option<&str>) -> Result<(), String> {
        if directory.scope != scope {
            return Err("REMOTE_ACCOUNT_CHANGED".into());
        }
        let payload = match device_id {
            Some(id) if directory.devices.iter().any(|device| device.id == id) => {
                json!({"mode":"remote", "targetDeviceId":id})
            }
            Some(_) => return Err("REMOTE_DEVICE_NOT_FOUND".into()),
            None => json!({"mode":"local"}),
        };
        let status = self.device_control("mode.set", payload).await?;
        let mode = if device_id.is_some() { "remote" } else { "local" };
        if status["mode"] != mode || active_device(&status) != device_id {
            return Err("REMOTE_SWITCH_FAILED".into());
        }
        Ok(())
    }

    async fn wait_device_directory(&self, device_id: &str, timeout: Duration) -> Result<RemoteDirectory, String> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            match self.directory(true).await {
                Ok(Some(directory)) => {
                    if !directory.devices.iter().any(|device| device.id == device_id) {
                        return Err("REMOTE_DEVICE_NOT_FOUND".into());
                    }
                    return Ok(directory);
                }
                Ok(None) => return Err("REMOTE_AUTH_REQUIRED".into()),
                Err(error) if remote_plugin_retryable(&error) && tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(REMOTE_PLUGIN_POLL_INTERVAL).await;
                }
                Err(error) => return Err(error),
            }
        }
    }
}

async fn remote_service_when_ready(app_handle: &AppHandle, label: &str, timeout: Duration) -> Result<RemoteService, String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        match remote_service(app_handle, label).await {
            Ok(service) => return Ok(service),
            Err(error) if remote_plugin_retryable(&error) && tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(REMOTE_PLUGIN_POLL_INTERVAL).await;
            }
            Err(error) => return Err(error),
        }
    }
}

#[tauri::command]
pub async fn get_remote_devices(webview: crate::Webview, list: bool) -> Result<Option<RemoteDirectory>, String> {
    crate::desktop::window::require_shell(&webview)?;
    remote_service(webview.app_handle(), webview.window().label()).await?.directory(list).await
}

#[tauri::command]
pub async fn switch_remote_device(webview: crate::Webview, scope: String, device_id: Option<String>) -> Result<(), String> {
    crate::desktop::window::require_shell(&webview)?;
    let window = webview.window();
    let app = webview.app_handle();
    let service = remote_service(app, window.label()).await?;
    let directory = service.directory(device_id.is_some()).await?.ok_or("REMOTE_ACCOUNT_CHANGED")?;
    let _transition = crate::service::workflow::acquire_core_transition().await?;
    if !instances::window_uses_profile(window.label(), &service.profile) {
        return Err("REMOTE_ACCOUNT_CHANGED".into());
    }
    if instances::attached_elsewhere_except(&service.profile, window.label(), DEVICE_WINDOW_LABEL_PREFIX) {
        return Err("REMOTE_PROFILE_SHARED".into());
    }
    let endpoint = instances::scope_sync(service.profile.clone(), || (instances::host(app), instances::port(app)));
    if endpoint != (service.host, service.port) {
        return Err("REMOTE_ACCOUNT_CHANGED".into());
    }
    service.set_mode(&directory, &scope, device_id.as_deref()).await
}

#[tauri::command]
pub async fn switch_remote_device_window(webview: crate::Webview, device_id: String) -> Result<(), String> {
    crate::desktop::window::require_shell(&webview)?;
    let window = webview.window();
    let app = webview.app_handle();
    let service = remote_service_when_ready(app, window.label(), REMOTE_PLUGIN_WAIT_TIMEOUT).await?;
    if service.profile != crate::service::profile::REMOTE_WINDOW_PROFILE {
        return Err("REMOTE_WINDOW_PROFILE_REQUIRED".into());
    }
    let directory = service.wait_device_directory(&device_id, REMOTE_PLUGIN_WAIT_TIMEOUT).await?;
    let _transition = crate::service::workflow::acquire_core_transition().await?;
    if !instances::window_uses_profile(window.label(), &service.profile) {
        return Err("REMOTE_ACCOUNT_CHANGED".into());
    }
    let endpoint = instances::scope_sync(service.profile.clone(), || (instances::host(app), instances::port(app)));
    if endpoint != (service.host, service.port) {
        return Err("REMOTE_ACCOUNT_CHANGED".into());
    }
    service.set_mode(&directory, &directory.scope, Some(&device_id)).await
}

#[tauri::command]
pub fn get_remote_shell_state(webview: crate::Webview) -> Result<Option<crate::desktop::window::RemoteShellState>, String> {
    crate::desktop::window::require_shell(&webview)?;
    Ok(crate::desktop::window::remote_shell_state(webview.app_handle(), webview.window().label()))
}

#[tauri::command]
pub async fn navigate_remote_harness(app: AppHandle, webview: crate::Webview, machine_id: Option<String>) -> Result<(), String> {
    crate::desktop::window::require_shell(&webview)?;
    let label = webview.window().label().to_owned();
    if let Some(machine_id) = machine_id {
        let machines = remote(webview.window(), app.clone(), "GET /api/tauri/remote/machines".into(), None).await?;
        let url = machine_tunnel_url(&machines, &machine_id)?;
        let origin = url.origin().ascii_serialization();
        let mut capability: Value = serde_json::from_str(include_str!("../../capabilities/hosted-shell.json")).map_err(|error| error.to_string())?;
        capability["identifier"] = format!("remote-shell-{label}-{}", url.port().ok_or("REMOTE_URL_INVALID")?).into();
        capability["webviews"] = serde_json::json!([webview.label()]);
        capability["remote"] = serde_json::json!({"urls": [format!("{origin}/*")]});
        app.add_capability(capability.to_string()).map_err(|error| error.to_string())?;
        tauri_runtime_electron::set_webview_trusted_origin(&webview, &origin).map_err(|error| error.to_string())?;
        crate::desktop::window::set_remote_shell(&app, &label, Some(crate::desktop::window::RemoteShellState { machine_id, trusted_origin: origin }));
        webview.navigate(url).map_err(|error| error.to_string())
    } else {
        let profile = crate::service::workflow::instances::window_profile(&app, &label);
        let (host, port) = crate::service::workflow::instances::scope_sync(profile, || {
            (
                crate::service::workflow::instances::host(&app),
                crate::service::workflow::instances::port(&app),
            )
        });
        let url = crate::config::get_dsh_service_url(host, port);
        crate::desktop::window::host_harness_document(app.clone(), webview, url).await?;
        crate::desktop::window::set_remote_shell(&app, &label, None);
        Ok(())
    }
}

/// 弹窗窗口 label 前缀（与 capability 的 `remote-*` glob 对应）。
const REMOTE_WINDOW_LABEL_PREFIX: &str = "remote-";

/// 窗口 label 里仅允许的字符（Tauri label 字符集：字母数字与 `- _ / :`），
/// 其余字符一律折叠为 `-`，避免任意 machineId 注入非法 label。
fn sanitize_label_part(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | ':') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// 校验隧道 URL：仅接受 `127.0.0.1` host 的明文 http（隧道由引擎建在
/// `127.0.0.1:<port>`，见插件 `RemoteLink`；与 capability `remote.urls`
/// `http://127.0.0.1:*` 精确对齐——`localhost`/`[::1]` 过守卫却命不中
/// capability，弹窗会静默退化为无 IPC 的纯 web，故在命令侧一并拒绝）。
fn validate_loopback_http_url(raw: &str) -> Result<tauri::Url, String> {
    let url: tauri::Url = raw
        .parse()
        .map_err(|err| format!("REMOTE_URL_INVALID: {err}"))?;
    if url.scheme() != "http" {
        return Err(format!(
            "REMOTE_URL_INVALID: scheme must be http, got {:?}",
            url.scheme()
        ));
    }
    if url.host_str() != Some("127.0.0.1") {
        return Err(format!(
            "REMOTE_URL_INVALID: only http://127.0.0.1:<port> tunnel URLs are allowed, got {:?}",
            url.host_str()
        ));
    }
    if url.port().is_none() || !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() || url.path() != "/" {
        return Err("REMOTE_URL_INVALID: expected a plain tunnel origin".into());
    }
    Ok(url)
}

#[tauri::command]
pub fn remote_bridge_ping() -> String {
    "ok".to_string()
}

fn profile_window_label(profile: &str, machine_id: &str) -> String {
    format!(
        "{REMOTE_WINDOW_LABEL_PREFIX}{}--{}",
        profile_label_token(profile),
        sanitize_label_part(machine_id)
    )
}

const DEVICE_WINDOW_LABEL_PREFIX: &str = "window-device-";

fn profile_label_token(profile: &str) -> String {
    profile
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn device_window_label(profile: &str, device_id: &str) -> String {
    format!(
        "{DEVICE_WINDOW_LABEL_PREFIX}{}--{}",
        profile_label_token(profile),
        sanitize_label_part(device_id)
    )
}

fn device_window_path(device_id: &str) -> Result<std::path::PathBuf, String> {
    if device_id.trim().is_empty() {
        return Err("REMOTE_WINDOW_FAILED: deviceId must not be empty".into());
    }
    let mut route = tauri::Url::parse("http://localhost/").expect("static URL");
    route
        .query_pairs_mut()
        .append_pair("remoteDeviceId", device_id);
    Ok(format!("index.html#{}", route.query().unwrap_or_default()).into())
}

/// 在固定隐藏档案的独立 Harness 进程中打开目标 Remote 设备窗口；同一时间只允许一个。
#[tauri::command]
pub async fn open_remote_device_window(
    webview: crate::Webview,
    device_id: String,
) -> Result<(), String> {
    crate::desktop::window::require_shell(&webview)?;
    let path = device_window_path(&device_id)?;
    let app = webview.app_handle();
    let source_profile = instances::window_profile(app, webview.label());
    if source_profile == crate::service::profile::REMOTE_WINDOW_PROFILE
        || instances::is_attached(crate::service::profile::REMOTE_WINDOW_PROFILE) {
        return Err("REMOTE_WINDOW_IN_USE".into());
    }
    let service = remote_service(app, webview.label()).await?;
    let settings = service.device_control("settings.get", json!({})).await
        .map_err(|error| format!("REMOTE_WINDOW_CONFIG_UNAVAILABLE: {error}"))?;
    let remote_config = settings.get("config").cloned()
        .filter(Value::is_object)
        .ok_or_else(|| "REMOTE_WINDOW_CONFIG_UNAVAILABLE: missing Remote plugin config".to_string())?;
    let _transition = crate::service::workflow::acquire_core_transition().await?;
    if instances::is_attached(crate::service::profile::REMOTE_WINDOW_PROFILE) {
        return Err("REMOTE_WINDOW_IN_USE".into());
    }
    let profiles_root = crate::config::get_dsh_data_path(app).join("profiles");
    tauri::async_runtime::spawn_blocking(move || {
        crate::service::profile::ensure_remote_window_profile_at(
            &profiles_root,
            &source_profile,
            &remote_config,
        )
    })
    .await
    .map_err(|error| format!("REMOTE_WINDOW_FAILED: {error}"))??;
    let profile = crate::service::profile::REMOTE_WINDOW_PROFILE;
    let label = device_window_label(profile, &device_id);
    let title = format!("DSH Remote · {device_id}");
    instances::bind_window(&label, profile);
    crate::desktop::builder::build_shell_window(app, label.clone(), &title, path, None)
        .map(|_| ())
        .inspect_err(|_| {
            instances::release_window(&label);
        })
        .map_err(|err| format!("REMOTE_WINDOW_FAILED: {err}"))
}

/// 打开（已开则聚焦）当前档案的远端窗口。
///
#[tauri::command]
pub async fn remote_open_window(
    window: crate::Window,
    app_handle: AppHandle,
    machine_id: String,
) -> Result<(), String> {
    if machine_id.trim().is_empty() {
        return Err("REMOTE_WINDOW_FAILED: machineId must not be empty".into());
    }
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    let label = profile_window_label(&profile, &machine_id);
    if let Some(existing) = app_handle.get_window(&label) {
        let _ = existing.set_focus();
        return Ok(());
    }
    let _transition = crate::service::workflow::acquire_core_transition().await?;
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    let label = profile_window_label(&profile, &machine_id);
    // 已有窗口：聚焦即可（再次「打开」同一机器的语义）。
    if let Some(existing) = app_handle.get_window(&label) {
        let _ = existing.set_focus();
        return Ok(());
    }
    let title = format!("DSH Remote · {machine_id}");
    crate::service::workflow::instances::bind_window(&label, &profile);
    let mut route = tauri::Url::parse("http://localhost/").expect("static URL");
    route
        .query_pairs_mut()
        .append_pair("remoteMachineId", &machine_id);
    let path = format!("index.html#{}", route.query().unwrap_or_default());
    crate::desktop::builder::build_shell_window(
        &app_handle,
        label.clone(),
        &title,
        path.into(),
        None,
    )
    .map(|_| ())
    .inspect_err(|_| {
        crate::service::workflow::instances::release_window(&label);
    })
    .map_err(|err| format!("REMOTE_WINDOW_FAILED: {err}"))
}

#[cfg(test)]
mod tests {
    use super::{device_window_label, device_window_path, machine_tunnel_url, remote_method, remote_request, remote_timeout, sanitize_label_part, validate_loopback_http_url, REMOTE_ENDPOINTS};
    use serde_json::{json, Value};
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    const GENERATED_REMOTE_ENDPOINTS: &str = include_str!("../../../../../packages/builtin-plugin-remote/src/shared/remote-endpoints.json");

    #[test]
    fn device_directory_excludes_both_local_ids_and_returns_only_device_fields() {
        let status = json!({"deviceId":"client", "host":{"deviceId":"host"}});
        let devices = json!([
            {"deviceId":"client","name":"Studio"}, {"deviceId":"host","name":"Studio"},
            {"deviceId":"a/b?#","name":"Studio","url":"http://untrusted.example/","online":true},
            {"deviceId":"lab","name":"Lab","online":false}, {"deviceId":"other","name":"Other"},
            {"deviceId":"a/b?#","name":"Duplicate"}, {"deviceId":"..","name":"Invalid"},
            {"deviceId":"b","name":"  "}, {}, null
        ]);
        assert_eq!(super::device_rows(&status, &devices), vec![
            super::RemoteDevice { name: "Studio".into(), id: "a/b?#".into(), online: true },
            super::RemoteDevice { name: "Lab".into(), id: "lab".into(), online: false },
            super::RemoteDevice { name: "Other".into(), id: "other".into(), online: false },
        ]);
    }

    fn test_service(port: u16) -> super::RemoteService {
        super::RemoteService { profile: "test".into(), host: None, port, cookie: "session=test".into() }
    }

    #[tokio::test]
    async fn device_control_uses_authenticated_local_rpc_and_rejects_mismatched_responses() {
        let (port, server) = response_server("200 OK", "", r#"{"type":"server-response","rpcId":"devices","result":{"ok":true,"value":[]}}"#).await;
        let result = test_service(port).device_control("devices", json!({})).await.unwrap();
        let (headers, body) = server.await.unwrap();
        assert_eq!(result, json!([]));
        assert!(headers.starts_with("POST /ds-harness-remote/devices HTTP/1.1"));
        assert!(headers.to_lowercase().contains("cookie: session=test"));
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({
            "type":"client-request", "rpcId":"devices", "method":"devices", "payload":{}
        }));
        let (port, server) = response_server("200 OK", "", r#"{"type":"server-response","rpcId":"status","result":{"ok":true,"value":[]}}"#).await;
        assert_eq!(test_service(port).device_control("devices", json!({})).await.unwrap_err(), "REMOTE_CONTROL_FAILED");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn remote_mode_only_switches_to_current_accounts_other_devices_and_confirms_the_target() {
        let status = json!({"mode":"remote", "deviceId":"client", "host":{"deviceId":"host"},
            "target":{"deviceId":"studio"}, "connectedTargetDeviceId":"previous"});
        let directory = super::RemoteDirectory {
            scope: "one".into(),
            active_id: super::active_device(&status).map(str::to_owned),
            devices: super::device_rows(&status, &json!([
                {"deviceId":"client", "name":"Client"}, {"deviceId":"host", "name":"Host"},
                {"deviceId":"studio", "name":"Studio", "online":true}
            ])),
        };
        assert_eq!(json!(directory), json!({"scope":"one", "activeId":"studio", "devices":[
            {"id":"studio", "name":"Studio", "online":true}
        ]}));
        let (port, server) = response_server("200 OK", "", r#"{"type":"server-response","rpcId":"mode.set","result":{"ok":true,"value":{"mode":"remote","connectedTargetDeviceId":"studio"}}}"#).await;
        let service = test_service(port);
        for target in [None, Some("studio")] {
            assert_eq!(service.set_mode(&directory, "two", target).await.unwrap_err(), "REMOTE_ACCOUNT_CHANGED");
        }
        for id in ["client", "host", "gone", ""] {
            assert_eq!(service.set_mode(&directory, "one", Some(id)).await.unwrap_err(), "REMOTE_DEVICE_NOT_FOUND");
        }
        service.set_mode(&directory, "one", Some("studio")).await.unwrap();
        let (headers, body) = server.await.unwrap();
        assert!(headers.starts_with("POST /ds-harness-remote/mode.set HTTP/1.1"));
        assert!(headers.to_lowercase().contains("cookie: session=test"));
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({
            "type":"client-request", "rpcId":"mode.set", "method":"mode.set",
            "payload":{"mode":"remote", "targetDeviceId":"studio"}
        }));
        let (port, server) = response_server("200 OK", "", r#"{"type":"server-response","rpcId":"mode.set","result":{"ok":true,"value":{"mode":"remote","target":{"deviceId":"other"}}}}"#).await;
        assert_eq!(test_service(port).set_mode(&directory, "one", Some("studio")).await.unwrap_err(), "REMOTE_SWITCH_FAILED");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn local_mode_omits_target_and_ignores_a_connected_but_inactive_device() {
        let directory = super::RemoteDirectory { scope: "one".into(), active_id: Some("studio".into()), devices: vec![] };
        let (port, server) = response_server("200 OK", "", r#"{"type":"server-response","rpcId":"mode.set","result":{"ok":true,"value":{"mode":"local","connectedTargetDeviceId":"studio"}}}"#).await;
        test_service(port).set_mode(&directory, "one", None).await.unwrap();
        let (_, body) = server.await.unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["payload"], json!({"mode":"local"}));
    }

    #[test]
    fn remote_navigation_uses_only_the_connected_machine_row() {
        let machines = json!({
            "items": [
                {"id": "m1", "state": "connected", "tunnelBaseUrl": "http://127.0.0.1:43123"},
                {"id": "m2", "state": "reconnecting", "tunnelBaseUrl": "http://127.0.0.1:43124"},
                {"id": "m3", "state": "connected", "tunnelBaseUrl": "http://example.com"}
            ]
        });
        assert_eq!(machine_tunnel_url(&machines, "m1").unwrap().as_str(), "http://127.0.0.1:43123/");
        assert_eq!(machine_tunnel_url(&machines, "m2").unwrap_err(), "REMOTE_MACHINE_NOT_CONNECTED");
        assert_eq!(machine_tunnel_url(&machines, "m4").unwrap_err(), "REMOTE_MACHINE_NOT_FOUND");
        assert!(machine_tunnel_url(&machines, "m3").unwrap_err().starts_with("REMOTE_URL_INVALID:"));
    }

    #[test]
    fn remote_navigation_resolves_discovered_machines_like_the_machine_list() {
        let machines = json!({
            "items": [
                {"id": "manual", "state": "connected", "tunnelBaseUrl": "http://127.0.0.1:43123"}
            ],
            "discovered": [
                {"id": "ssh-host", "state": "connected", "tunnelBaseUrl": "http://127.0.0.1:43124"},
                {"id": "ssh-offline", "state": "disconnected"},
                {"id": "ssh-tunnel-missing", "state": "connected"}
            ]
        });
        assert_eq!(
            machine_tunnel_url(&machines, "ssh-host").unwrap().as_str(),
            "http://127.0.0.1:43124/"
        );
        assert_eq!(
            machine_tunnel_url(&machines, "ssh-offline").unwrap_err(),
            "REMOTE_MACHINE_NOT_CONNECTED"
        );
        assert_eq!(
            machine_tunnel_url(&machines, "ssh-tunnel-missing").unwrap_err(),
            "REMOTE_MACHINE_NOT_CONNECTED"
        );
        assert_eq!(
            machine_tunnel_url(&machines, "manual").unwrap().as_str(),
            "http://127.0.0.1:43123/"
        );
    }

    #[test]
    fn remote_windows_are_isolated_by_profile() {
        assert_ne!(
            super::profile_window_label("a", "machine"),
            super::profile_window_label("b", "machine")
        );
        assert_eq!(
            super::profile_window_label("a", "machine"),
            super::profile_window_label("a", "machine")
        );
        assert_ne!(
            super::profile_window_label("a-b", "machine"),
            super::profile_window_label("a_b", "machine")
        );
    }

    #[test]
    fn remote_device_windows_are_profile_scoped_and_carry_the_target() {
        assert_eq!(
            device_window_label("a", "studio x"),
            "window-device-61--studio-x"
        );
        assert_ne!(
            device_window_label("a", "studio"),
            device_window_label("b", "studio")
        );
        assert_eq!(
            device_window_path("studio/x").unwrap(),
            std::path::PathBuf::from("index.html#remoteDeviceId=studio%2Fx")
        );
        assert!(device_window_path(" ").is_err());
    }

    fn directory_responses(devices: Value) -> Vec<(u16, String)> {
        vec![
            (200, r#"{"type":"server-response","rpcId":"client.authorization.status","result":{"ok":true,"value":{"hasCredentials":true}}}"#.into()),
            (200, r#"{"type":"server-response","rpcId":"status","result":{"ok":true,"value":{"mode":"local","deviceId":"client","serverUrl":"https://server.example","host":{"account":"owner","deviceId":"host"}}}}"#.into()),
            (200, json!({"type":"server-response","rpcId":"devices","result":{"ok":true,"value":devices}}).to_string()),
        ]
    }

    async fn sequence_server(responses: Vec<(u16, String)>) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for (status, body) in responses {
                tokio::time::timeout(Duration::from_secs(3), async {
                    let (socket, _) = listener.accept().await.unwrap();
                    let mut socket = BufReader::new(socket);
                    let mut length = 0;
                    loop {
                        let mut line = String::new();
                        assert_ne!(socket.read_line(&mut line).await.unwrap(), 0);
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = value.trim().parse().unwrap();
                        }
                    }
                    let mut request_body = vec![0; length];
                    socket.read_exact(&mut request_body).await.unwrap();
                    let reason = if status == 404 { "404 Not Found" } else { "200 OK" };
                    let response = format!(
                        "HTTP/1.1 {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    socket.get_mut().write_all(response.as_bytes()).await.unwrap();
                })
                .await
                .expect("isolated loopback server must finish within three seconds");
            }
        });
        (port, server)
    }

    #[tokio::test]
    async fn device_window_waits_for_the_remote_plugin_and_rejects_missing_devices() {
        let mut responses = vec![(404, String::new())];
        responses.extend(directory_responses(json!([
            {"deviceId": "studio", "name": "Studio", "online": true}
        ])));
        let (port, server) = sequence_server(responses).await;
        let directory = test_service(port)
            .wait_device_directory("studio", Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(directory.devices.len(), 1);
        server.await.unwrap();

        let (port, server) = sequence_server(directory_responses(json!([]))).await;
        assert_eq!(
            test_service(port)
                .wait_device_directory("studio", Duration::from_secs(1))
                .await
                .unwrap_err(),
            "REMOTE_DEVICE_NOT_FOUND"
        );
        server.await.unwrap();
    }

    async fn response_server(
        status: &str,
        headers: &str,
        body: &str,
    ) -> (u16, tokio::task::JoinHandle<(String, Vec<u8>)>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
            body.len()
        );
        let server = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(3), async move {
                let (socket, _) = listener.accept().await.unwrap();
                let mut socket = BufReader::new(socket);
                let mut headers = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    assert_ne!(socket.read_line(&mut line).await.unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    headers.push_str(&line);
                }
                let mut body = vec![0; length];
                socket.read_exact(&mut body).await.unwrap();
                socket
                    .get_mut()
                    .write_all(response.as_bytes())
                    .await
                    .unwrap();
                (headers, body)
            })
            .await
            .expect("isolated loopback server must finish within three seconds")
        });
        (port, server)
    }

    #[test]
    fn remote_whitelist_matches_generated_endpoints() {
        let generated: Vec<String> = serde_json::from_str(GENERATED_REMOTE_ENDPOINTS)
            .expect("generated endpoint manifest must be valid JSON");
        for method in &generated {
            let (verb, path) = remote_method(method).expect("generated endpoint must be allowed");
            assert_eq!(format!("{verb} {path}"), method.as_str());
        }
        let mut generated = generated;
        let mut expected = REMOTE_ENDPOINTS.iter().map(|method| (*method).to_string()).collect::<Vec<_>>();
        generated.sort();
        expected.sort();
        assert_eq!(generated, expected);
    }

    #[test]
    fn remote_core_reads_allow_for_ssh_and_release_lookup_latency() {
        for path in ["/api/tauri/remote/core/current", "/api/tauri/remote/core/versions"] {
            assert_eq!(
                remote_timeout(&reqwest::Method::GET, path),
                Duration::from_secs(60)
            );
        }
        assert_eq!(
            remote_timeout(&reqwest::Method::GET, "/api/tauri/remote/machines"),
            Duration::from_secs(10)
        );
        assert_eq!(
            remote_timeout(&reqwest::Method::POST, "/api/tauri/remote/machines/install"),
            Duration::from_secs(600)
        );
    }

    #[test]
    fn remote_core_download_waits_only_for_the_task_to_be_accepted() {
        assert_eq!(
            remote_timeout(&reqwest::Method::POST, "/api/tauri/remote/core/install"),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn remote_whitelist_rejects_unknown_verbs_paths_and_urls() {
        for method in [
            "",
            "GET",
            "get /api/tauri/remote/machines",
            "PUT /api/tauri/remote/machines",
            "GET /api/tauri/remote/machines/connect",
            "POST /api/tauri/remote/machines/events",
            "GET /api/tauri/remote/machines?machineId=m1",
            "GET /api/tauri/remote/machines/../settings",
            "GET /api/tauri/remote/machines/",
            "GET  /api/tauri/remote/machines",
            "GET /api/tauri/remote/machines\n",
            "GET http://127.0.0.1:3080/api/tauri/remote/machines",
            "GET https://example.com/api/tauri/remote/machines",
            "GET //example.com/api/tauri/remote/machines",
            "GET /api/other",
        ] {
            assert_eq!(
                remote_method(method).unwrap_err(),
                format!("REMOTE_METHOD_INVALID: {method}")
            );
        }
    }

    #[tokio::test]
    async fn remote_get_forwards_encoded_primitive_query_without_body() {
        let (port, server) = response_server("200 OK", "", r#"{"events":[]}"#).await;
        let (verb, path) = remote_method("GET /api/tauri/remote/machines/events").unwrap();
        let result = remote_request(
            port,
            verb,
            path,
            Some(json!({"machineId": "m /&?中", "sinceSeq": 42, "flag": false, "absent": null})),
        )
        .await;
        let (headers, body) = server.await.unwrap();
        assert_eq!(result.unwrap(), json!({"events": []}));
        let target = headers
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap();
        let url = tauri::Url::parse(&format!("http://127.0.0.1{target}")).unwrap();
        assert_eq!(url.path(), "/api/tauri/remote/machines/events");
        let query: std::collections::BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            query,
            std::collections::BTreeMap::from([
                ("machineId".to_string(), "m /&?中".to_string()),
                ("sinceSeq".to_string(), "42".to_string()),
                ("flag".to_string(), "false".to_string()),
            ])
        );
        assert!(body.is_empty());
    }

    #[tokio::test]
    async fn remote_mutations_forward_json_body_and_preserve_http_verb() {
        for method in [
            "POST /api/tauri/remote/machines/connect",
            "DELETE /api/tauri/remote/machines",
        ] {
            let (port, server) = response_server("200 OK", "", r#"{"ok":true}"#).await;
            let (verb, path) = remote_method(method).unwrap();
            let result = remote_request(port, verb, path, Some(json!({"machineId": "m1"}))).await;
            let (headers, body) = server.await.unwrap();
            assert_eq!(result.unwrap(), json!({"ok": true}));
            assert_eq!(
                headers.lines().next().unwrap(),
                format!("{method} HTTP/1.1")
            );
            assert!(headers
                .to_ascii_lowercase()
                .contains("content-type: application/json\r\n"));
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({"machineId": "m1"})
            );
        }
    }

    #[tokio::test]
    async fn remote_absent_or_null_payload_sends_no_query_or_body() {
        for method in [
            "GET /api/tauri/remote/machines",
            "POST /api/tauri/remote/machines/install",
        ] {
            for payload in [None, Some(Value::Null)] {
                let (port, server) = response_server("200 OK", "", "null").await;
                let (verb, path) = remote_method(method).unwrap();
                let result = remote_request(port, verb, path, payload).await;
                let (headers, body) = server.await.unwrap();
                assert_eq!(result.unwrap(), Value::Null);
                assert_eq!(
                    headers.lines().next().unwrap(),
                    format!("{method} HTTP/1.1")
                );
                assert!(body.is_empty());
            }
        }
    }

    #[tokio::test]
    async fn remote_success_tolerates_empty_or_non_json_body() {
        for (status, body) in [
            ("204 No Content", ""),
            ("200 OK", ""),
            ("201 Created", "not JSON"),
        ] {
            let (port, server) = response_server(status, "", body).await;
            let (verb, path) = remote_method("POST /api/tauri/remote/settings").unwrap();
            let result = remote_request(port, verb, path, None).await;
            server.await.unwrap();
            assert_eq!(result.unwrap(), Value::Null);
        }
    }

    #[tokio::test]
    async fn remote_missing_api_is_distinct_from_other_http_failures() {
        for (status, expected) in [("404 Not Found", "404"), ("405 Method Not Allowed", "405")] {
            let (port, server) = response_server(status, "", r#"{"error":"disabled"}"#).await;
            let (verb, path) = remote_method("GET /api/tauri/remote/settings").unwrap();
            let result = remote_request(port, verb, path, None).await;
            server.await.unwrap();
            assert_eq!(
                result.unwrap_err(),
                format!("REMOTE_API_MISSING: {expected}")
            );
        }
    }

    #[tokio::test]
    async fn remote_http_failures_keep_server_error_message_or_status() {
        for (body, expected) in [
            (
                r#"{"error":"SSH refused","message":"ignored"}"#,
                "SSH refused",
            ),
            (r#"{"message":"bootstrap failed"}"#, "bootstrap failed"),
            ("not JSON", "HTTP 500"),
            ("", "HTTP 500"),
        ] {
            let (port, server) = response_server("500 Internal Server Error", "", body).await;
            let (verb, path) = remote_method("POST /api/tauri/remote/machines/test").unwrap();
            let result = remote_request(port, verb, path, None).await;
            server.await.unwrap();
            assert_eq!(
                result.unwrap_err(),
                format!("REMOTE_REQUEST_FAILED: {expected}")
            );
        }
    }

    #[tokio::test]
    async fn remote_unreachable_service_is_not_reported_as_missing_api() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (verb, path) = remote_method("GET /api/tauri/remote/machines").unwrap();
        let error = remote_request(port, verb, path, None).await.unwrap_err();
        assert!(
            error.starts_with("REMOTE_REQUEST_FAILED:"),
            "unexpected error: {error}"
        );
    }

    #[tokio::test]
    async fn remote_redirects_are_rejected_without_contacting_target() {
        let target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        for location in [
            format!("http://{}/outside", target.local_addr().unwrap()),
            "https://example.invalid/outside".to_string(),
        ] {
            let (port, server) =
                response_server("302 Found", &format!("Location: {location}\r\n"), "").await;
            let (verb, path) = remote_method("GET /api/tauri/remote/machines").unwrap();
            let result = remote_request(port, verb, path, None).await;
            server.await.unwrap();
            assert_eq!(result.unwrap_err(), "REMOTE_REQUEST_FAILED: HTTP 302");
        }
        assert_eq!(
            target.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[tokio::test]
    async fn remote_invalid_get_payload_is_rejected_before_connecting() {
        let (verb, path) = remote_method("GET /api/tauri/remote/machines/events").unwrap();
        for payload in [json!([]), json!({"machineId": {"nested": true}})] {
            let error = remote_request(0, verb.clone(), path, Some(payload))
                .await
                .unwrap_err();
            assert!(
                error.starts_with("REMOTE_PAYLOAD_INVALID:"),
                "unexpected error: {error}"
            );
        }
    }

    #[test]
    fn label_part_keeps_tauri_charset_and_folds_the_rest() {
        assert_eq!(sanitize_label_part("abc-123"), "abc-123");
        assert_eq!(sanitize_label_part("a_b/c:d"), "a_b/c:d");
        // 空格、点、@ 等非法字符折叠为 '-'，防止注入越权 label
        assert_eq!(sanitize_label_part("a b.c@d"), "a-b-c-d");
        assert_eq!(sanitize_label_part("机器"), "--");
    }

    #[test]
    fn loopback_http_urls_pass_validation() {
        for raw in ["http://127.0.0.1:3080", "http://127.0.0.1:49152/"] {
            let url = validate_loopback_http_url(raw)
                .unwrap_or_else(|err| panic!("{raw} should pass: {err}"));
            assert_eq!(url.scheme(), "http");
        }
    }

    #[test]
    fn non_loopback_or_non_http_urls_are_rejected() {
        for raw in [
            "https://127.0.0.1:3080",  // https 不允许（隧道是明文回环）
            "http://192.168.1.5:3080", // 非回环
            "http://example.com",      // 公网域名
            "http://localhost:3080",   // 命不中 capability remote.urls，命令侧一并拒绝
            "http://[::1]:3080",       // 同上：与 127.0.0.1 精确对齐
            "file:///etc/passwd",      // 非 http scheme
            "not a url",               // 解析失败
            "",                        // 空
        ] {
            let err = validate_loopback_http_url(raw)
                .err()
                .unwrap_or_else(|| panic!("{raw:?} should be rejected"));
            assert!(
                err.starts_with("REMOTE_URL_INVALID:"),
                "error should carry the protocol prefix: {err}"
            );
        }
    }

}
