use std::net::{IpAddr, Ipv4Addr};
use tauri::Manager;

fn url_host_matches(url: &tauri::Url, expected: Option<IpAddr>) -> bool {
    let expected = crate::config::canonical_service_host(
        expected.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    );
    crate::config::url_ip_host(url) == Some(expected)
}

pub(super) fn launch_url_in(text: &str, host: Option<IpAddr>, port: u16) -> Option<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("dsh web: "))
        .filter_map(|value| tauri::Url::parse(value.trim()).ok())
        .find(|url| {
            url.scheme() == "http"
                && url_host_matches(url, host)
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

fn ready_launch_url(
    port: u16,
    owned: bool,
    launch: Option<&(u16, String)>,
) -> Result<String, String> {
    if !owned {
        return Err("HARNESS_NOT_OWNED: no Harness process is owned by this app".into());
    }
    launch
        .filter(|(owned_port, _)| *owned_port == port)
        .map(|(_, url)| url.clone())
        .ok_or_else(|| "HARNESS_NOT_READY: waiting for this Harness process launch URL".into())
}

pub fn launch_url(port: u16) -> Result<String, String> {
    let instance = super::instances::instance();
    let process = instance
        .process
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let owned = process.is_some();
    let generation = instance
        .launch_url
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let output = generation.lock().unwrap_or_else(|error| error.into_inner());
    ready_launch_url(port, owned, output.as_ref())
}

pub(crate) fn login_url<R: tauri::Runtime>(
    app: &crate::AppHandle<R>,
    window_label: &str,
) -> Result<String, String> {
    let profile = super::instances::window_profile(app, window_label);
    super::instances::scope_sync(profile, || {
        let port = super::instances::port(app);
        launch_url(port)
    })
}

pub(crate) async fn authenticated_host(
    app: &crate::AppHandle,
    port: u16,
) -> Result<tauri_runtime_electron::AuthenticatedWebHost, String> {
    let instance = super::instances::instance();
    let launch = launch_url(port)?;
    let mut cached = instance.authenticated_host.lock().await;
    if let Some((generation, host)) = cached.as_ref()
        && generation == &launch
    {
        return Ok(host.clone());
    }
    let client = app
        .state::<tauri_runtime_electron::ElectronClient>()
        .inner()
        .clone();
    let host = tauri_runtime_electron::authenticate_web_host(&client, &launch)
        .await
        .map_err(|error| format!("HARNESS_AUTH_FAILED: {error}"))?;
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
            assert_eq!(launch_url_in(line, None, 3080), None, "{line}");
        }
    }

    #[test]
    fn launch_url_accepts_only_the_official_ready_line_for_the_owned_port() {
        let output = "Starting plugins...\ndsh web: http://127.0.0.1:3081/?token=other-port\ndsh web: http://127.0.0.1:3080/?token=fresh\n";
        assert_eq!(
            launch_url_in(output, None, 3080).as_deref(),
            Some("http://127.0.0.1:3080/?token=fresh")
        );
        assert_eq!(launch_url_in(output, None, 3082), None);
        assert_eq!(
            launch_url_in("[info] dsh web: http://127.0.0.1:3080/?token=old", None, 3080),
            None
        );
    }

    #[test]
    fn ready_launch_url_requires_ownership_and_the_owned_port() {
        let launch = (3080, "http://127.0.0.1:3080/?token=current".to_string());
        assert_eq!(
            ready_launch_url(3080, true, Some(&launch)).unwrap(),
            "http://127.0.0.1:3080/?token=current"
        );
        assert!(
            ready_launch_url(3080, false, Some(&launch))
                .unwrap_err()
                .starts_with("HARNESS_NOT_OWNED")
        );
        assert!(
            ready_launch_url(3081, true, Some(&launch))
                .unwrap_err()
                .starts_with("HARNESS_NOT_READY")
        );
        assert!(
            ready_launch_url(3080, true, None)
                .unwrap_err()
                .starts_with("HARNESS_NOT_READY")
        );
    }

    #[test]
    fn launch_url_matches_the_configured_bind_address() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

        let lan = Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)));
        let output = "dsh web: http://192.168.1.20:4000/?token=fresh\n";
        assert_eq!(
            launch_url_in(output, lan, 4000).as_deref(),
            Some("http://192.168.1.20:4000/?token=fresh")
        );
        // 绑定到指定网卡后，核心不会再打印回环地址；把回环行当成启动信号会连错目标。
        assert_eq!(launch_url_in(output, None, 4000), None);
        assert_eq!(
            launch_url_in("dsh web: http://127.0.0.1:4000/?token=fresh\n", lan, 4000),
            None
        );

        let v6 = Some(IpAddr::V6(Ipv6Addr::LOCALHOST));
        assert_eq!(
            launch_url_in("dsh web: http://[::1]:4000/?token=fresh\n", v6, 4000).as_deref(),
            Some("http://[::1]:4000/?token=fresh")
        );
        // 核心会把 IPv4-mapped IPv6 归一成点分四段，桌面端必须按同一地址匹配。
        assert_eq!(
            launch_url_in(
                "dsh web: http://127.0.0.1:4000/?token=fresh\n",
                Some(IpAddr::V6("::ffff:127.0.0.1".parse().unwrap())),
                4000
            )
            .as_deref(),
            Some("http://127.0.0.1:4000/?token=fresh")
        );
    }
}
