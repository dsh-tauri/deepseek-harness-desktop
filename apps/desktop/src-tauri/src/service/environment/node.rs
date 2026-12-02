use crate::AppHandle;
use crate::config;
use crate::service::download;
use async_trait::async_trait;
use std::path::PathBuf;

use super::{EnvTracker, Environment};

/// Node.js 运行时：CEF 运行时不带 Node，dsh 与 pnpm 一律跑独立分发的发行版。
///
/// 离线包把发行版放进 `$Resources/node`（见 `.github/actions/prepare-bundle-resources`）；
/// 普通安装包在首次启动时按 pnpm 同样的「下载 → SHA-256 校验 → 解压」流程补装到依赖
/// 托管根。debug 构建优先复用 `PATH` 上的 node，开发与 E2E 因此不必每次下载。
pub struct Node;

impl Node {
    fn bundled_present(&self, app: &AppHandle) -> bool {
        config::get_node_binary_path(app).is_file()
    }
}

/// 下载并解开 Node.js 发行版（已就绪时直接返回安装根）。
async fn ensure_node(app: &AppHandle, tracker: &mut EnvTracker<'_>) -> Result<PathBuf, String> {
    let dest = config::get_node_install_path(app);
    if config::get_node_binary_path(app).is_file() {
        return Ok(dest);
    }
    tracker.start_phase("download", "下载 Node.js 运行时");
    let url = config::get_node_download_url()?;
    let name = url.rsplit('/').next().unwrap_or("node").to_string();
    let buffer = download::download_file(tracker, url)
        .await
        .map_err(|error| format!("NODE_DOWNLOAD_FAILED: {error}"))?;
    download::verify_sha256(&buffer, config::get_node_sha256()?)
        .map_err(|error| format!("NODE_INTEGRITY_FAILED: {error}"))?;
    tracker.end_phase();
    tracker.start_phase("extract", "解压 Node.js 运行时");
    download::ensure_extract(tracker, name, buffer, dest.clone())
        .await
        .map_err(|error| format!("NODE_EXTRACT_FAILED: {error}"))?;
    tracker.end_phase();
    Ok(dest)
}

#[async_trait]
impl Environment for Node {
    fn key(&self) -> &'static str {
        config::DEP_NODE
    }

    fn title(&self) -> &'static str {
        "Node.js 运行时"
    }

    fn version(&self, app: &AppHandle) -> Option<String> {
        config::node_executable(app)
            .ok()
            .and_then(|node| config::get_node_version_of_path(&node))
    }

    fn installed(&self, app: &AppHandle) -> bool {
        config::node_executable(app).is_ok()
    }

    fn record_mapping(&self, app: &AppHandle) {
        if self.bundled_present(app) {
            let managed = config::get_node_install_path(app);
            config::dependencies::record(app, config::DEP_NODE, Some(managed));
        }
    }

    fn phases(&self) -> usize {
        2
    }

    async fn ensure(
        &self,
        app: &AppHandle,
        _target: Option<&str>,
        tracker: &mut EnvTracker<'_>,
    ) -> Result<bool, String> {
        if self.installed(app) {
            self.record_mapping(app);
            return Ok(false);
        }
        // 随包归档（便携包、安装器未执行解压的形态）优先于下载：离线机器补不上运行时。
        if super::bundle::pending(app, config::DEP_NODE) {
            super::bundle::install(app, config::DEP_NODE, tracker).await?;
            tracker.skip_phases(self.phases().saturating_sub(1));
            self.record_mapping(app);
            return Ok(true);
        }
        ensure_node(app, tracker).await?;
        self.record_mapping(app);
        Ok(true)
    }
}
