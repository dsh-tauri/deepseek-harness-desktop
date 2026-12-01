//! npm registry 元数据：`@deepseek-ai/dsh` 的版本列表与更新判定。
//!
//! 取代原 GitHub pkg 仓库的 release / tag 映射：npm 版本号是干净的 SemVer，同一版本
//! 不可重发，dist-tags 直接给出 latest 通道，不再需要从 tag 里反解版本与构建号。

use crate::config;
use std::collections::BTreeMap;
use std::time::Duration;

/// npm registry 官方源。
pub const NPM_REGISTRY_URL: &str = "https://registry.npmjs.org/";
/// npmmirror 镜像源（国内），元数据与 tarball 同源同步。
pub const NPM_MIRROR_URL: &str = "https://registry.npmmirror.com/";

/// 按下载地域选择 registry：镜像只换主机，包名与版本号完全一致。
pub fn registry_base(region: config::Region) -> &'static str {
    match region {
        config::Region::Domestic => NPM_MIRROR_URL,
        config::Region::Overseas => NPM_REGISTRY_URL,
    }
}

/// 包文档地址：scoped 包的 `/` 必须转义成 `%2F`。
pub fn package_document_url(base: &str, name: &str) -> String {
    format!("{base}{}", name.replace('/', "%2F"))
}

/// 版本是否预览版：预发布段含非 rc 的预览标记（preview / beta / alpha / canary / next）。
/// rc 不算预览版：核心更新照常提示。
pub fn is_preview_version(version: &str) -> bool {
    let Ok(parsed) = semver::Version::parse(version) else {
        return false;
    };
    const PREVIEW_MARKERS: [&str; 5] = ["preview", "beta", "alpha", "canary", "next"];
    parsed
        .pre
        .as_str()
        .split('.')
        .any(|identifier| PREVIEW_MARKERS.iter().any(|marker| identifier.starts_with(marker)))
}

/// 版本列表规整：剔除无法解析的条目、去重，按 SemVer 从新到旧排列。
pub fn sorted_versions(versions: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut parsed: Vec<(semver::Version, String)> = versions
        .into_iter()
        .filter_map(|version| {
            semver::Version::parse(&version)
                .ok()
                .map(|parsed| (parsed, version))
        })
        .collect();
    parsed.sort_by(|(left, _), (right, _)| right.cmp(left));
    parsed.dedup_by(|(left, _), (right, _)| left == right);
    parsed.into_iter().map(|(_, version)| version).collect()
}

/// 更新提示的载荷：只暴露干净版本号（构建号留在发布侧）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateInfo {
    pub version: String,
}

/// 更新判定结果（调用方据此提示用户或修正记录）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCheck {
    /// 无更新
    UpToDate,
    /// 无更新，但本地记录滞后于实际安装文件，需要修正记录
    HealUpToDate,
    /// 有更新
    UpdateAvailable,
}

/// 结合已装版本与 npm 上的最新版本判定是否有新版核心可用。
///
/// 版本号是唯一身份：比已装版本大即有更新；比已装版本小说明记录滞后于文件
/// （例如手动装过高版本），此时只需修正记录而非提示更新。
pub fn resolve_update(installed: Option<&str>, latest: Option<&str>) -> UpdateCheck {
    let (Some(installed), Some(latest)) = (installed, latest) else {
        return UpdateCheck::UpToDate;
    };
    match (
        semver::Version::parse(installed).ok(),
        semver::Version::parse(latest).ok(),
    ) {
        (Some(installed), Some(latest)) if installed == latest => UpdateCheck::UpToDate,
        (Some(installed), Some(latest)) if latest > installed => UpdateCheck::UpdateAvailable,
        (Some(_), Some(_)) => UpdateCheck::HealUpToDate,
        _ if installed == latest => UpdateCheck::UpToDate,
        _ => UpdateCheck::UpdateAvailable,
    }
}

fn client<R: tauri::Runtime>(app: &crate::AppHandle<R>) -> Result<reqwest::Client, String> {
    config::proxy::http_client_builder(app)?
        .user_agent("deepseek-harness-desktop")
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| format!("NPM_CLIENT_FAILED: {error}"))
}

async fn package_document<R: tauri::Runtime>(
    app: &crate::AppHandle<R>,
) -> Result<serde_json::Value, String> {
    let url = package_document_url(registry_base(config::detect_region()), config::DSH_NPM_NAME);
    let response = client(app)?
        .get(&url)
        .send()
        .await
        .map_err(|error| format!("NPM_REGISTRY_FAILED: {error}"))?
        .error_for_status()
        .map_err(|error| format!("NPM_REGISTRY_FAILED: {error}"))?;
    response
        .json()
        .await
        .map_err(|error| format!("NPM_REGISTRY_INVALID: {error}"))
}

/// 全部发行版本（含预览版），按 SemVer 从新到旧。
pub async fn fetch_versions<R: tauri::Runtime>(
    app: &crate::AppHandle<R>,
) -> Result<Vec<String>, String> {
    let document = package_document(app).await?;
    let versions = document
        .get("versions")
        .and_then(|value| value.as_object())
        .ok_or_else(|| "NPM_REGISTRY_INVALID: package document has no versions".to_string())?;
    Ok(sorted_versions(versions.keys().cloned().collect::<Vec<_>>()))
}

/// dist-tags（latest / next / 其它通道）到版本号的映射。
pub async fn fetch_dist_tags<R: tauri::Runtime>(
    app: &crate::AppHandle<R>,
) -> Result<BTreeMap<String, String>, String> {
    let document = package_document(app).await?;
    let tags = document
        .get("dist-tags")
        .and_then(|value| value.as_object())
        .ok_or_else(|| "NPM_REGISTRY_INVALID: package document has no dist-tags".to_string())?;
    Ok(tags
        .iter()
        .filter_map(|(tag, version)| Some((tag.clone(), version.as_str()?.to_string())))
        .collect())
}

/// 最新稳定版（`dist-tags.latest`）；解析不到合法 SemVer 时返回 None。
pub async fn fetch_latest<R: tauri::Runtime>(
    app: &crate::AppHandle<R>,
) -> Result<Option<String>, String> {
    let latest = fetch_dist_tags(app).await?.remove("latest");
    Ok(latest.filter(|version| semver::Version::parse(version).is_ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_follows_region_and_keeps_package_identity() {
        assert_eq!(registry_base(config::Region::Overseas), NPM_REGISTRY_URL);
        assert_eq!(registry_base(config::Region::Domestic), NPM_MIRROR_URL);
        assert_eq!(
            package_document_url(NPM_REGISTRY_URL, "@deepseek-ai/dsh"),
            "https://registry.npmjs.org/@deepseek-ai%2Fdsh"
        );
    }

    #[test]
    fn preview_detection_keeps_rc_on_the_update_channel() {
        for preview in ["0.2.3-alpha.1", "0.2.3-beta.2", "0.2.3-canary.9", "0.3.0-next.1"] {
            assert!(is_preview_version(preview), "{preview} must be preview");
        }
        for stable in ["0.2.2", "0.2.2-rc.5", "0.2.3-rc.10"] {
            assert!(!is_preview_version(stable), "{stable} must not be preview");
        }
        assert!(!is_preview_version("not-a-version"));
    }

    #[test]
    fn version_list_is_deduplicated_and_newest_first() {
        let versions = sorted_versions([
            "0.2.2-rc.9".to_string(),
            "0.2.2-rc.10".to_string(),
            "0.2.3".to_string(),
            "0.2.2-rc.9".to_string(),
            "garbage".to_string(),
        ]);
        assert_eq!(versions, ["0.2.3", "0.2.2-rc.10", "0.2.2-rc.9"]);
    }

    #[test]
    fn update_check_compares_versions_not_tags() {
        assert_eq!(resolve_update(None, None), UpdateCheck::UpToDate);
        assert_eq!(resolve_update(Some("0.2.2-rc.5"), None), UpdateCheck::UpToDate);
        assert_eq!(
            resolve_update(Some("0.2.2-rc.5"), Some("0.2.2-rc.5")),
            UpdateCheck::UpToDate
        );
        assert_eq!(
            resolve_update(Some("0.2.2-rc.5"), Some("0.2.2-rc.10")),
            UpdateCheck::UpdateAvailable
        );
        assert_eq!(
            resolve_update(Some("0.2.3"), Some("0.2.2-rc.10")),
            UpdateCheck::HealUpToDate
        );
    }
}
