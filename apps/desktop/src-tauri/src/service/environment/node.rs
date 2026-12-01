use crate::AppHandle;
use crate::config;
use async_trait::async_trait;
use std::path::PathBuf;

use super::{EnvTracker, Environment};

/// Node 运行时：现阶段由随包 Electron 以 Node 模式提供，不单独下载。
pub struct Node;

#[async_trait]
impl Environment for Node {
    fn key(&self) -> &'static str {
        "node"
    }

    fn title(&self) -> &'static str {
        "Node.js 运行时"
    }

    fn install_path(&self, app: &AppHandle) -> PathBuf {
        config::get_base_dir(app).join("node")
    }

    fn version(&self, app: &AppHandle) -> Option<String> {
        Some(config::get_active_node_version(app)).filter(|version| !version.is_empty())
    }

    fn installed(&self, app: &AppHandle) -> bool {
        config::node_executable(app).is_ok()
    }

    fn record_mapping(&self, _app: &AppHandle) {}

    fn phases(&self) -> usize {
        0
    }

    async fn ensure(
        &self,
        app: &AppHandle,
        _target: Option<&str>,
        _tracker: &mut EnvTracker<'_>,
    ) -> Result<bool, String> {
        if self.installed(app) {
            return Ok(false);
        }
        Err("NODE_RUNTIME_MISSING: bundled runtime does not provide node".to_string())
    }
}
