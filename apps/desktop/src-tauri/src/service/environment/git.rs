use crate::AppHandle;
use crate::config;
use crate::service::download;
use async_trait::async_trait;

use super::{EnvTracker, Environment};

/// Windows 免安装 MinGit：插件的 git 托管依赖需要可用的 git。
pub struct Git;

#[async_trait]
impl Environment for Git {
    fn key(&self) -> &'static str {
        config::dependencies::DEP_GIT
    }

    fn title(&self) -> &'static str {
        "Git 环境"
    }

    fn version(&self, app: &AppHandle) -> Option<String> {
        config::find_system_git_binary()
            .map(|git| git.display().to_string())
            .or_else(|| {
                config::git_runtime_ready(app)
                    .then(|| config::MINGIT_VERSION.to_string())
            })
    }

    fn installed(&self, app: &AppHandle) -> bool {
        if let Some(system_git) = config::find_system_git_binary() {
            log::info!(
                "Detected usable system Git ({}), skipping bundled MinGit",
                system_git.display()
            );
            return true;
        }
        config::git_runtime_ready(app)
    }

    fn record_mapping(&self, app: &AppHandle) {
        let system = config::find_system_git_binary().is_some();
        let managed = config::get_mingit_install_path(app);
        config::dependencies::record(
            app,
            config::dependencies::DEP_GIT,
            (!system).then_some(managed),
        );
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
        if super::bundle::pending(app, config::dependencies::DEP_GIT) {
            super::bundle::install(app, config::dependencies::DEP_GIT, tracker).await?;
            tracker.skip_phases(self.phases().saturating_sub(1));
            self.record_mapping(app);
            return Ok(true);
        }
        tracker.start_phase("download", "下载 Git 环境");
        let url = config::get_mingit_download_url()?;
        let name = url.rsplit('/').next().unwrap_or("mingit.zip").to_string();
        let buffer = download::download_file(tracker, url)
            .await
            .map_err(|error| format!("MINGIT_DOWNLOAD_FAILED: {error}"))?;
        download::verify_sha256(&buffer, config::get_mingit_sha256()?)
            .map_err(|error| format!("MINGIT_INTEGRITY_FAILED: {error}"))?;
        tracker.end_phase();
        tracker.start_phase("extract", "解压 Git 环境");
        let dest = config::get_mingit_install_path(app);
        download::ensure_extract(tracker, name, buffer, dest)
            .await
            .map_err(|error| format!("MINGIT_EXTRACT_FAILED: {error}"))?;
        tracker.end_phase();
        self.record_mapping(app);
        Ok(true)
    }
}