use serde::Serialize;

use crate::AppHandle;
use crate::service::core;

use super::instances;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartupCore {
    pub id: String,
    pub source: String,
    pub version: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartupDiagnostics {
    pub active_core: Option<StartupCore>,
    pub fallback_core: Option<StartupCore>,
    pub last_exit: Option<instances::ProcessExit>,
    pub service_log_path: String,
    pub desktop_log_path: String,
}

fn core_info(core: core::CoreRef) -> StartupCore {
    StartupCore {
        id: core.id,
        source: core.source.as_str().to_string(),
        version: core.version,
    }
}

pub fn startup_diagnostics(app_handle: &AppHandle) -> StartupDiagnostics {
    let active_core = core::active_core_ref(app_handle);
    let fallback_core = core::fallback_core_ref(app_handle);
    StartupDiagnostics {
        active_core: Some(core_info(active_core)),
        fallback_core: fallback_core.map(core_info),
        last_exit: instances::last_process_exit(),
        service_log_path: crate::config::get_service_log_path(app_handle)
            .to_string_lossy()
            .into_owned(),
        desktop_log_path: crate::config::get_base_dir(app_handle)
            .join("logs")
            .join("desktop.log")
            .to_string_lossy()
            .into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_serialize_to_the_frontend_contract() {
        let value = serde_json::to_value(StartupDiagnostics {
            active_core: Some(StartupCore {
                id: "local".into(),
                source: "local".into(),
                version: "0.4.0-rc.1".into(),
            }),
            fallback_core: Some(StartupCore {
                id: "app-bundled".into(),
                source: "app".into(),
                version: "0.4.0-rc.2".into(),
            }),
            last_exit: Some(instances::ProcessExit {
                pid: 4321,
                exit_code: Some(1),
            }),
            service_log_path: "/logs/tauri/dsh-web.log".into(),
            desktop_log_path: "/logs/desktop.log".into(),
        })
        .expect("serialize startup diagnostics");
        assert_eq!(
            value,
            serde_json::json!({
                "activeCore": { "id": "local", "source": "local", "version": "0.4.0-rc.1" },
                "fallbackCore": { "id": "app-bundled", "source": "app", "version": "0.4.0-rc.2" },
                "lastExit": { "pid": 4321, "exitCode": 1 },
                "serviceLogPath": "/logs/tauri/dsh-web.log",
                "desktopLogPath": "/logs/desktop.log"
            })
        );
    }
}
