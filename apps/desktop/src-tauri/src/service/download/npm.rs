use crate::AppHandle;
use crate::config;
use std::collections::BTreeMap;
use std::time::Duration;

pub const NPM_REGISTRY_URL: &str = "https://registry.npmjs.org/";
pub const NPM_MIRROR_URL: &str = "https://registry.npmmirror.com/";

pub fn registry_base_for_region(region: config::Region) -> &'static str {
    match region {
        config::Region::Domestic => NPM_MIRROR_URL,
        config::Region::Overseas => NPM_REGISTRY_URL,
    }
}

pub fn resolve_registry_base(region: config::Region, configured: Option<String>) -> String {
    configured.unwrap_or_else(|| registry_base_for_region(region).to_string())
}

pub fn registry_base(app: &AppHandle) -> String {
    resolve_registry_base(config::detect_region(), config::get_core_npm_registry(app))
}

pub fn package_document_url(base: &str, name: &str) -> String {
    format!("{base}{}", name.replace('/', "%2F"))
}

pub fn is_preview_version(version: &str) -> bool {
    let Ok(parsed) = semver::Version::parse(version) else {
        return false;
    };
    const PREVIEW_MARKERS: [&str; 5] = ["preview", "beta", "alpha", "canary", "next"];
    parsed.pre.as_str().split('.').any(|identifier| {
        PREVIEW_MARKERS
            .iter()
            .any(|marker| identifier.starts_with(marker))
    })
}

pub fn sorted_versions(versions: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut parsed: Vec<(semver::Version, String)> = versions
        .into_iter()
        .filter_map(|version| {
            crate::service::fs_guard::validate_id(&version).ok()?;
            semver::Version::parse(&version)
                .ok()
                .map(|parsed| (parsed, version))
        })
        .collect();
    parsed.sort_by(|(left, _), (right, _)| right.cmp(left));
    parsed.dedup_by(|(left, _), (right, _)| left == right);
    parsed.into_iter().map(|(_, version)| version).collect()
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub core_asar: bool,
}

fn client(app: &AppHandle) -> Result<reqwest::Client, String> {
    config::proxy::http_client_builder(app)?
        .user_agent("deepseek-harness-desktop")
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| format!("NPM_CLIENT_FAILED: {error}"))
}

async fn package_document(app: &AppHandle) -> Result<serde_json::Value, String> {
    let url = package_document_url(&registry_base(app), config::DSH_NPM_NAME);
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

pub async fn fetch_versions(app: &AppHandle) -> Result<Vec<String>, String> {
    let document = package_document(app).await?;
    let versions = document
        .get("versions")
        .and_then(|value| value.as_object())
        .ok_or_else(|| "NPM_REGISTRY_INVALID: package document has no versions".to_string())?;
    Ok(sorted_versions(
        versions.keys().cloned().collect::<Vec<_>>(),
    ))
}

pub async fn fetch_dist_tags(app: &AppHandle) -> Result<BTreeMap<String, String>, String> {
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

pub async fn fetch_latest(app: &AppHandle) -> Result<Option<String>, String> {
    let latest = fetch_dist_tags(app).await?.remove("latest");
    Ok(latest.filter(|version| semver::Version::parse(version).is_ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_follows_region_and_keeps_package_identity() {
        assert_eq!(
            registry_base_for_region(config::Region::Overseas),
            NPM_REGISTRY_URL
        );
        assert_eq!(
            registry_base_for_region(config::Region::Domestic),
            NPM_MIRROR_URL
        );
        assert_eq!(
            package_document_url(NPM_REGISTRY_URL, "@deepseek-ai/dsh"),
            "https://registry.npmjs.org/@deepseek-ai%2Fdsh"
        );
    }

    #[test]
    fn configured_registry_overrides_the_region_default() {
        assert_eq!(
            resolve_registry_base(config::Region::Overseas, Some(NPM_MIRROR_URL.to_string())),
            NPM_MIRROR_URL
        );
        assert_eq!(
            resolve_registry_base(config::Region::Domestic, Some(NPM_REGISTRY_URL.to_string())),
            NPM_REGISTRY_URL
        );
        assert_eq!(
            resolve_registry_base(config::Region::Domestic, None),
            NPM_MIRROR_URL
        );
    }

    #[test]
    fn preview_detection_keeps_rc_on_the_update_channel() {
        for preview in [
            "0.2.3-alpha.1",
            "0.2.3-beta.2",
            "0.2.3-canary.9",
            "0.3.0-next.1",
        ] {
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
            "0.3.0+build.1".to_string(),
        ]);
        assert_eq!(versions, ["0.2.3", "0.2.2-rc.10", "0.2.2-rc.9"]);
    }
}
