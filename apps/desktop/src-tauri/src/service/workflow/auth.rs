use tauri_runtime_cef::RequestHeader;

pub(super) fn launch_url_in(text: &str, port: u16) -> Option<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("dsh web: "))
        .filter_map(|value| tauri::Url::parse(value.trim()).ok())
        .find(|url| {
            url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1")
                && url.port() == Some(port)
                && url.path() == "/"
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && url
                    .query_pairs()
                    .any(|(key, value)| key == "token" && !value.is_empty())
        })
        .map(Into::into)
}

pub fn launch_url(port: u16) -> Result<String, String> {
    let instance = super::instances::instance();
    let process = instance
        .process
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if process.is_none() {
        return Err("HARNESS_NOT_OWNED: no Harness process is owned by this app".into());
    }
    let generation = instance
        .launch_url
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let output = generation.lock().unwrap_or_else(|error| error.into_inner());
    output
        .as_ref()
        .filter(|(owned_port, _)| *owned_port == port)
        .map(|(_, url)| url.clone())
        .ok_or_else(|| "HARNESS_NOT_READY: waiting for this Harness process launch URL".into())
}

/// 受信 Harness 文档的身份：文档地址与它的 origin。
///
/// 绑定材料由 CEF 提供：origin 是这个文档唯一可信的宿主机，登录态落在窗口自己的
/// 持久会话里（见 [`session_partition`]），承载文档的 webview 用
/// [`HarnessHost::request_headers`] 把会话 Cookie 按 origin 注进请求，用
/// `set_trusted_origins` 把主 frame 导航钉在这个 origin 上。
#[derive(Clone, Debug)]
pub(crate) struct HarnessHost {
    document_url: String,
    backend_origin: String,
}

impl HarnessHost {
    pub fn document_url(&self) -> &str {
        &self.document_url
    }

    pub fn backend_origin(&self) -> &str {
        &self.backend_origin
    }

    /// 从 cookie jar 里取出该文档 origin 的 Cookie 请求头。
    pub fn cookie_header(&self, webview: &tauri::Webview) -> Result<String, String> {
        let url = tauri::Url::parse(&self.document_url).map_err(|error| error.to_string())?;
        let cookies = webview
            .cookies_for_url(url)
            .map_err(|error| format!("HARNESS_COOKIE_FAILED: {error}"))?;
        Ok(cookies
            .iter()
            .map(|cookie| format!("{}={}", cookie.name(), cookie.value()))
            .collect::<Vec<_>>()
            .join("; "))
    }

    /// 注入到这个文档 origin 请求上的会话头。
    ///
    /// jar 里还没有会话（首次带 token 导航）时返回空：那一次由服务端的 Set-Cookie
    /// 建立登录态，用空 Cookie 覆盖反倒会把导航判成未登录。
    pub fn request_headers(&self, webview: &tauri::Webview) -> Result<Vec<RequestHeader>, String> {
        let cookie = self.cookie_header(webview)?;
        Ok(if cookie.is_empty() {
            Vec::new()
        } else {
            vec![RequestHeader::new(self.backend_origin(), "Cookie", cookie)]
        })
    }
}

/// 窗口的持久会话名。
///
/// 同一窗口里的主文档与它承载的 guest 共用一个名字，才能共用一份落盘 cookie jar；
/// profile 取自窗口绑定的档案，换档案即换会话。
pub(crate) fn session_partition<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    label: &str,
) -> String {
    let mut suffix = format!(
        "{}-{label}",
        super::instances::window_profile(app, label)
    );
    suffix.retain(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    let mut key = format!("persist:dsh-{suffix}");
    key.truncate(128);
    key
}

pub(crate) async fn authenticated_host(
    _app: &tauri::AppHandle,
    port: u16,
) -> Result<HarnessHost, String> {
    let launch = launch_url(port)?;
    let instances = super::instances::instance();
    let mut cached = instances.authenticated_host.lock().await;
    if let Some((generation, host)) = cached.as_ref()
        && generation == &launch
    {
        return Ok(host.clone());
    }
    let url = tauri::Url::parse(&launch).map_err(|error| format!("HARNESS_AUTH_FAILED: {error}"))?;
    let host = HarnessHost {
        document_url: launch.clone(),
        backend_origin: url.origin().ascii_serialization(),
    };
    if launch_url(port)? != launch {
        return Err("HARNESS_AUTH_STALE: launch URL changed during authentication".into());
    }
    *cached = Some((launch, host.clone()));
    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_url_rejects_non_loopback_or_tokenless_output() {
        for line in [
            "dsh web: http://127.0.0.1:3080/",
            "dsh web: http://127.0.0.1:3080/?token=",
            "dsh web: https://127.0.0.1:3080/?token=secret",
            "dsh web: http://example.test:3080/?token=secret",
            "dsh web: http://127.0.0.1:3080/api/?token=secret",
        ] {
            assert_eq!(launch_url_in(line, 3080), None, "{line}");
        }
    }

    #[test]
    fn launch_url_accepts_only_the_official_ready_line_for_the_owned_port() {
        let output = "Starting plugins...\ndsh web: http://127.0.0.1:3081/?token=other-port\ndsh web: http://127.0.0.1:3080/?token=fresh\n";
        assert_eq!(
            launch_url_in(output, 3080).as_deref(),
            Some("http://127.0.0.1:3080/?token=fresh")
        );
        assert_eq!(launch_url_in(output, 3082), None);
        assert_eq!(
            launch_url_in("[info] dsh web: http://127.0.0.1:3080/?token=old", 3080),
            None
        );
    }

    #[test]
    fn session_partition_names_the_profile_of_the_window() {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        crate::service::workflow::instances::bind_window("partition-window", "desktop");
        assert_eq!(
            session_partition(app.handle(), "partition-window"),
            "persist:dsh-desktop-partition-window"
        );
        crate::service::workflow::instances::release_window("partition-window");
    }
}
