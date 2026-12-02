use crate::AppHandle;
use crate::config;
use crate::service::download;
use async_trait::async_trait;
use std::path::PathBuf;

use super::{EnvTracker, Environment};

/// pnpm 包管理器：dsh 的插件命令与核心安装都经它执行。
pub struct Pnpm;

impl Pnpm {
    fn bundled_present(&self, app: &AppHandle) -> bool {
        config::get_pnpm_binary_path(app).exists()
    }
}

/// 下载并解开捆绑版 pnpm（已存在时直接返回路径）。
pub async fn ensure_bundled(
    app: &AppHandle,
    tracker: &mut EnvTracker<'_>,
) -> Result<PathBuf, String> {
    let dest = config::get_pnpm_install_path(app);
    if config::get_pnpm_binary_path(app).exists() {
        return Ok(dest);
    }
    // 随包归档优先：它在安装期被解压并删除，剩下的下载路径才需要联网。
    if super::bundle::pending(app, config::dependencies::DEP_PNPM) {
        return super::bundle::install(app, config::dependencies::DEP_PNPM, tracker).await;
    }
    tracker.start_phase("download", "下载 pnpm 包管理器");
    let url = config::get_pnpm_download_url();
    let name = url.rsplit('/').next().unwrap_or("pnpm.tgz").to_string();
    let buffer = download::download_file(tracker, url)
        .await
        .map_err(|error| format!("PNPM_DOWNLOAD_FAILED: {error}"))?;
    download::verify_sha256(&buffer, config::PNPM_SHA256)
        .map_err(|error| format!("PNPM_INTEGRITY_FAILED: {error}"))?;
    tracker.end_phase();
    tracker.start_phase("extract", "解压 pnpm 包管理器");
    download::ensure_extract(tracker, name, buffer, dest.clone())
        .await
        .map_err(|error| format!("PNPM_EXTRACT_FAILED: {error}"))?;
    tracker.end_phase();
    Ok(dest)
}

#[async_trait]
impl Environment for Pnpm {
    fn key(&self) -> &'static str {
        config::dependencies::DEP_PNPM
    }

    fn title(&self) -> &'static str {
        "pnpm 包管理器"
    }

    fn version(&self, app: &AppHandle) -> Option<String> {
        let manifest = config::get_pnpm_install_path(app).join("package.json");
        config::dsh_version_at(&manifest)
    }

    fn installed(&self, app: &AppHandle) -> bool {
        if crate::service::cli::find_user_pnpm(app).is_some() {
            log::info!("Detected user-installed pnpm, skipping bundled pnpm");
            return true;
        }
        self.bundled_present(app)
    }

    fn record_mapping(&self, app: &AppHandle) {
        let managed = config::get_pnpm_install_path(app);
        if self.bundled_present(app) {
            config::dependencies::record(app, config::dependencies::DEP_PNPM, Some(managed));
        } else if crate::service::cli::find_user_pnpm(app).is_some() {
            config::dependencies::record(app, config::dependencies::DEP_PNPM, None);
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
        let archived = super::bundle::pending(app, config::dependencies::DEP_PNPM);
        ensure_bundled(app, tracker).await?;
        if archived {
            // 归档只有「解压」一个阶段，下载路径的两个阶段在此跳过第二个。
            tracker.skip_phases(self.phases().saturating_sub(1));
        }
        self.record_mapping(app);
        Ok(true)
    }
}