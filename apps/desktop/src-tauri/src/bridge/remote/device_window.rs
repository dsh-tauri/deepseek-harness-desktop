use super::lease::{WindowGrant, WindowLease};
use super::{instances, remote_service};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::Manager;

struct DeviceWindow {
    target: Option<(String, String)>,
    lease: Option<WindowLease>,
}

#[derive(Default)]
pub(crate) struct DeviceWindows(Mutex<HashMap<String, DeviceWindow>>);

pub(crate) fn forget_device_window(app: &crate::AppHandle, label: &str) {
    if let Some(windows) = app.try_state::<DeviceWindows>() {
        windows.0.lock().unwrap().remove(label);
    }
}

#[tauri::command]
pub async fn open_remote_device_window(
    webview: crate::Webview,
    scope: String,
    device_id: String,
) -> Result<(), String> {
    crate::desktop::window::require_shell(&webview)?;
    let app = webview.app_handle();
    let _transition = crate::service::workflow::acquire_core_transition().await?;
    let profile = instances::window_profile(app, webview.label());
    if !instances::window_uses_profile(webview.label(), &profile) || device_id.trim().is_empty() {
        return Err("REMOTE_WINDOW_FAILED".into());
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let label = format!("window-device-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    app.state::<DeviceWindows>().0.lock().unwrap().insert(
        label.clone(),
        DeviceWindow { target: Some((scope, device_id)), lease: None },
    );
    instances::bind_window(&label, &profile);
    crate::desktop::builder::build_shell_window(
        app, label.clone(), "DSH Remote", "index.html".into(), None,
    ).map(|_| ()).map_err(|_| {
        forget_device_window(app, &label);
        instances::release_window(&label);
        "REMOTE_WINDOW_FAILED".into()
    })
}

#[tauri::command]
pub async fn connect_remote_device_window(webview: crate::Webview) -> Result<WindowGrant, String> {
    crate::desktop::window::require_shell(&webview)?;
    let app = webview.app_handle();
    let label = webview.label();
    let windows = app.state::<DeviceWindows>();
    let (scope, device_id) = windows.0.lock().unwrap().get_mut(label)
        .and_then(|slot| slot.target.take()).ok_or("REMOTE_WINDOW_CLOSED")?;
    let service = remote_service(app, label).await.map_err(|_| "REMOTE_CONTROL_FAILED")?;
    let (lease, grant) = service.open_device_window(&scope, &device_id, || {
        windows.0.lock().unwrap().contains_key(label)
    }).await?;
    let mut slots = windows.0.lock().unwrap();
    let slot = slots.get_mut(label).ok_or("REMOTE_WINDOW_CLOSED")?;
    slot.lease = Some(lease);
    Ok(grant)
}

#[tauri::command]
pub fn close_remote_device_window(webview: crate::Webview) -> Result<(), String> {
    crate::desktop::window::require_shell(&webview)?;
    forget_device_window(webview.app_handle(), webview.label());
    Ok(())
}

#[cfg(test)]
#[test]
fn only_the_local_device_shell_can_claim_or_close_its_grant() {
    use tauri::ipc::Origin;

    let mut context = crate::application_context();
    let authority = context.runtime_authority_mut();
    let label = "window-device-1";
    let remote = Origin::Remote { url: tauri::Url::parse("https://host.example/").unwrap() };
    for command in ["connect_remote_device_window", "close_remote_device_window"] {
        assert!(authority.resolve_access(command, label, label, &Origin::Local).is_some());
        assert!(authority.resolve_access(command, "main", "main", &Origin::Local).is_none());
        assert!(authority.resolve_access(command, label, label, &remote).is_none());
    }
}
