//! 随包运行时归档（`resources/*.tgz`）：Windows 安装包只分发单文件，安装器在安装期
//! 解压到 `dependencies/` 并删除归档（见 `.github/actions/prepare-bundle-resources`）。
//!
//! 安装器之外的形态（便携 zip、开发镜像、安装器未执行解压的降级路径）在这里于首次启动
//! 时解一次并删除归档：正常安装路径上归档已在安装期被删掉，`pending` 直接返回 false。
//!
//! 落点是该依赖的托管根（Windows 清单写 `$InstallDir/dependencies/<name>`）。安装目录
//! 对当前用户只读时（perMachine 安装到 Program Files）退到用户依赖根，并把映射写过去
//! ——下载路径落盘的也是这个位置，两者不冲突。

use crate::AppHandle;
use crate::config;
use crate::config::dependencies;
use crate::service::download;
use std::path::{Path, PathBuf};

use super::EnvTracker;

/// 依赖键 → 随包归档名（与 `.github/actions/prepare-bundle-resources` 一致）。
pub fn archive_name(key: &str) -> Option<&'static str> {
    match key {
        dependencies::DEP_DSH => Some(config::DSH_CORE_ARCHIVE),
        config::DEP_NODE => Some(config::NODE_ARCHIVE),
        dependencies::DEP_PNPM => Some(config::PNPM_ARCHIVE),
        dependencies::DEP_GIT => Some(config::GIT_ARCHIVE),
        _ => None,
    }
}

/// 随包归档路径：文件不存在时返回 None（安装器解压后已删除）。
pub fn archive_path(app: &AppHandle, key: &str) -> Option<PathBuf> {
    let root = config::manifest::resource_root(app)?;
    let path = root.join(archive_name(key)?);
    path.is_file().then_some(path)
}

/// 是否有待解压的随包归档。
pub fn pending(app: &AppHandle, key: &str) -> bool {
    archive_path(app, key).is_some()
}

/// 把随包归档解压到该依赖的托管根并回写映射；返回解压出来的安装根。
pub async fn install(
    app: &AppHandle,
    key: &str,
    tracker: &mut EnvTracker<'_>,
) -> Result<PathBuf, String> {
    let archive = archive_path(app, key)
        .ok_or_else(|| format!("BUNDLE_ARCHIVE_MISSING: no bundled archive for {key}"))?;
    let managed = dependencies::managed_root(app, key);
    match extract(app, key, &archive, managed.clone(), tracker).await {
        Ok(()) => {
            dependencies::record(app, key, Some(managed.clone()));
            Ok(managed)
        }
        Err(error) => {
            let fallback = dependencies::deps_root(app).join(key);
            if fallback == managed {
                return Err(error);
            }
            log::warn!(
                "BUNDLE_EXTRACT_FALLBACK: {key}: {error}; retrying under {}",
                fallback.display()
            );
            extract(app, key, &archive, fallback.clone(), tracker).await?;
            dependencies::record(app, key, Some(fallback.clone()));
            Ok(fallback)
        }
    }
}

/// 解压归档并核对入口真的落盘（归档损坏时不留一个「看似装好」的托管根）。
async fn extract(
    app: &AppHandle,
    key: &str,
    archive: &Path,
    dest: PathBuf,
    tracker: &mut EnvTracker<'_>,
) -> Result<(), String> {
    let name = archive
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("bundle.tgz")
        .to_string();
    tracker.start_phase("extract", &format!("解压随包运行时 {name}"));
    // 归档是本地文件：读进内存后复用下载链路的解压（剥单层顶层目录 + 原子切换）。
    let buffer = tokio::fs::read(archive)
        .await
        .map_err(|error| format!("BUNDLE_READ_FAILED: {}: {error}", archive.display()))?;
    let result = download::ensure_extract(tracker, name, buffer, dest.clone()).await;
    tracker.end_phase();
    result.map_err(|error| format!("BUNDLE_EXTRACT_FAILED: {error}"))?;
    let entry = dependencies::binary_path_at(app, &dest, key);
    if !entry.is_file() {
        return Err(format!(
            "BUNDLE_EXTRACT_INCOMPLETE: {} has no entry at {}",
            archive.display(),
            entry.display()
        ));
    }
    // 解出来就不再留副本（与安装器一致）。安装目录只读时删除会失败，只记日志：
    // 那是安装器没跑解压的降级形态，多占一份归档不该让首启失败。
    if let Err(error) = tokio::fs::remove_file(archive).await {
        log::warn!(
            "BUNDLE_ARCHIVE_KEEP: cannot remove {} after extraction: {error}",
            archive.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_dependency_has_one_archive_name() {
        for (key, name) in [
            (dependencies::DEP_DSH, "dsh-core.tgz"),
            (config::DEP_NODE, "node.tgz"),
            (dependencies::DEP_PNPM, "pnpm.tgz"),
            (dependencies::DEP_GIT, "git.tgz"),
        ] {
            assert_eq!(archive_name(key), Some(name), "{key}");
        }
        assert_eq!(archive_name("unknown"), None);
    }
}
