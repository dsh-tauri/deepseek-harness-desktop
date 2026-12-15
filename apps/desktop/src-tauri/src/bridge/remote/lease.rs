use super::RemoteService;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(super) struct WindowLease {
    service: RemoteService,
    id: String,
}

impl Drop for WindowLease {
    fn drop(&mut self) {
        let service = self.service.clone();
        let payload = json!({"leaseId": self.id});
        tauri::async_runtime::spawn(async move {
            let _ = service.device_control("desktop.window.close", payload).await;
        });
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowGrant {
    pub(super) url: String,
    pub(super) browser_grant: String,
    pub(super) expires_at: u64,
}

impl WindowGrant {
    fn expired(&self) -> bool {
        i128::from(self.expires_at) <= time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000
    }

    fn parse(value: Value, device_id: &str) -> Result<Self, String> {
        if value["version"] != 1 || value["targetDeviceId"] != device_id {
            return Err("INVALID_MESSAGE".into());
        }
        let grant: Self = serde_json::from_value(value).map_err(|_| "INVALID_MESSAGE")?;
        let url = tauri::Url::parse(&grant.url).map_err(|_| "INVALID_MESSAGE")?;
        if url.scheme() != "https"
            || grant.url.strip_suffix('/').unwrap_or(&grant.url) != url.origin().ascii_serialization()
            || grant.browser_grant.len() != 43
            || !grant.browser_grant.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || grant.expires_at > 9_007_199_254_740_991
            || grant.expired()
        {
            return Err("INVALID_MESSAGE".into());
        }
        Ok(grant)
    }
}

pub(super) fn window_error(code: &str) -> String {
    match code {
        "METHOD_NOT_FOUND" | "FEATURE_NOT_SUPPORTED" | "PARALLEL_CONNECTIONS_UNSUPPORTED"
        | "WINDOW_ALREADY_OPEN" | "REMOTE_NOT_CONNECTED" | "INVALID_MESSAGE" | "RPC_TIMEOUT"
        | "CANCELLED" | "DSH_WEB_NOT_READY" | "TUNNEL_UNAVAILABLE" | "RATE_LIMITED" => code.into(),
        "REMOTE_API_MISSING: 404" | "REMOTE_API_MISSING: 405" => "METHOD_NOT_FOUND".into(),
        _ => "REMOTE_CONTROL_FAILED".into(),
    }
}

impl RemoteService {
    pub(super) async fn open_device_window(
        self,
        scope: &str,
        device_id: &str,
        active: impl Fn() -> bool,
    ) -> Result<(WindowLease, WindowGrant), String> {
        let directory = self.directory(true).await.map_err(|e| window_error(&e))?
            .filter(|directory| directory.scope == scope).ok_or("REMOTE_ACCOUNT_CHANGED")?;
        if !directory.devices.iter().any(|device| device.id == device_id) {
            return Err("REMOTE_DEVICE_NOT_FOUND".into());
        }
        if !active() {
            return Err("CANCELLED".into());
        }
        let value = self.device_control("desktop.window.open", json!({"targetDeviceId": device_id})).await?;
        let id = value["leaseId"].as_str().filter(|id| {
            id.len() == 36 && id.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
        }).ok_or("INVALID_MESSAGE")?;
        let lease = WindowLease { service: self, id: id.into() };
        if !active() {
            return Err("CANCELLED".into());
        }
        let grant = WindowGrant::parse(value, device_id)?;
        let result = lease.service.device_control("desktop.window.confirm", json!({"leaseId": lease.id})).await?;
        if result["confirmed"] != true || grant.expired() {
            return Err("INVALID_MESSAGE".into());
        }
        Ok((lease, grant))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{respond, test_service};
    use tokio::{net::TcpListener, task::JoinHandle};

    const SCOPE: &str = "2163b7cdaf14c7f63605af19e309cc341ca61f269adb38591c88548b13ea8f32";
    const ID: &str = "169fa082-dccb-49b8-8e75-c12ca76a2e76";

    fn opened() -> Value {
        json!({
            "version": 1, "targetDeviceId": "studio", "leaseId": ID,
            "url": "https://studio.example/", "browserGrant": "A".repeat(43),
            "expiresAt": 4102444800000_u64
        })
    }

    async fn gateway(steps: Vec<(&'static str, Value)>) -> (RemoteService, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let service = test_service(listener.local_addr().unwrap().port());
        let server = tokio::spawn(async move {
            let directory = [
                ("client.authorization.status", json!({"hasCredentials":true})),
                ("status", json!({
                    "mode":"remote", "target":{"deviceId":"other"}, "serverUrl":"https://server.example",
                    "deviceId":"client", "host":{"account":"owner"}
                })),
                ("devices", json!([{"deviceId":"studio", "name":"Studio", "online":false}])),
            ];
            for (method, value) in directory.into_iter().chain(steps) {
                let payload = match method {
                    "desktop.window.open" => json!({"targetDeviceId":"studio"}),
                    "desktop.window.confirm" | "desktop.window.close" => json!({"leaseId":ID}),
                    _ => json!({}),
                };
                let result = if value["ok"] == false { value } else { json!({"ok":true, "value":value}) };
                let body = json!({"type":"server-response", "rpcId":method, "result":result});
                let (headers, data) = respond(&listener, "200 OK", "", &body.to_string()).await;
                assert_eq!(headers.lines().next().unwrap(), format!("POST /ds-harness-remote/{method} HTTP/1.1"));
                assert!(headers.to_ascii_lowercase().contains("cookie: session=test\r\n"));
                assert_eq!(serde_json::from_slice::<Value>(&data).unwrap(), json!({
                    "type":"client-request", "method":method, "rpcId":method, "payload":payload
                }));
            }
        });
        (service, server)
    }

    #[tokio::test]
    async fn window_confirms_before_returning_only_browser_fields_and_closes_on_drop() {
        let (service, server) = gateway(vec![
            ("desktop.window.open", opened()),
            ("desktop.window.confirm", json!({"confirmed":true})),
            ("desktop.window.close", json!({"closed":true})),
        ]).await;
        let (lease, grant) = service.open_device_window(SCOPE, "studio", || true).await.unwrap();
        assert_eq!(json!(grant), json!({
            "url":"https://studio.example/", "browserGrant":"A".repeat(43), "expiresAt":4102444800000_u64
        }));
        drop(lease);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn window_rejects_stale_scope_or_missing_target_before_open() {
        for (scope, id, expected) in [
            ("stale", "studio", "REMOTE_ACCOUNT_CHANGED"),
            (SCOPE, "missing", "REMOTE_DEVICE_NOT_FOUND"),
        ] {
            let (service, server) = gateway(vec![]).await;
            assert_eq!(service.open_device_window(scope, id, || true).await.err().unwrap(), expected);
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn window_rejects_unsupported_gateway_or_invalid_lease_without_confirming() {
        let mut invalid = opened();
        invalid["leaseId"] = json!("not-a-uuid");
        let unsupported = json!({"ok":false,"error":{"details":{"remoteCode":"METHOD_NOT_FOUND"}}});
        for (result, expected) in [(unsupported, "METHOD_NOT_FOUND"), (invalid, "INVALID_MESSAGE")] {
            let (service, server) = gateway(vec![("desktop.window.open", result)]).await;
            assert_eq!(service.open_device_window(SCOPE, "studio", || true).await.err().unwrap(), expected);
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn late_response_is_released_without_confirmation() {
        let (service, server) = gateway(vec![
            ("desktop.window.open", opened()),
            ("desktop.window.close", json!({"closed":true})),
        ]).await;
        let active = std::cell::Cell::new(true);
        let result = service.open_device_window(SCOPE, "studio", || active.replace(false)).await;
        assert_eq!(result.err().unwrap(), "CANCELLED");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn window_releases_mismatched_grant_without_confirming() {
        let mut value = opened();
        value["targetDeviceId"] = json!("other");
        let (service, server) = gateway(vec![
            ("desktop.window.open", value),
            ("desktop.window.close", json!({"closed":false})),
        ]).await;
        assert_eq!(service.open_device_window(SCOPE, "studio", || true).await.err().unwrap(), "INVALID_MESSAGE");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn failed_confirmation_closes_lease_and_exposes_only_known_codes() {
        let failure = |code: &str| json!({"ok":false, "error":{
            "message":"secret", "details":{"remoteCode":code}
        }});
        for (result, expected) in [
            (failure("PARALLEL_CONNECTIONS_UNSUPPORTED"), "PARALLEL_CONNECTIONS_UNSUPPORTED"),
            (failure("secret"), "REMOTE_CONTROL_FAILED"),
            (json!({"confirmed":false}), "INVALID_MESSAGE"),
        ] {
            let (service, server) = gateway(vec![
                ("desktop.window.open", opened()),
                ("desktop.window.confirm", result),
                ("desktop.window.close", json!({"closed":true})),
            ]).await;
            assert_eq!(service.open_device_window(SCOPE, "studio", || true).await.err().unwrap(), expected);
            server.await.unwrap();
        }
    }

    #[test]
    fn grant_rejects_unsafe_origins_invalid_tokens_and_expiration() {
        for (field, invalid) in [
            ("version", json!(2)),
            ("url", json!("http://studio.example/")),
            ("url", json!("https://user:password@studio.example/")),
            ("url", json!("https://studio.example/path/..")),
            ("url", json!("https://studio.example/?token=secret")),
            ("url", json!("https://studio.example/#secret")),
            ("browserGrant", json!("a".repeat(42))),
            ("browserGrant", json!("+".repeat(43))),
            ("expiresAt", json!(1)),
        ] {
            let mut value = opened();
            value[field] = invalid;
            assert_eq!(WindowGrant::parse(value, "studio").err().unwrap(), "INVALID_MESSAGE", "{field}");
        }
    }
}
