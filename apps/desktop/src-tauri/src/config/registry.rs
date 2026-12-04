//! npm registry 地址规范化与优先级：桌面设置 > profile `.npmrc` > 用户 `.npmrc` > 官方源。

pub const OFFICIAL_NPM_REGISTRY: &str = "https://registry.npmjs.org/";

pub fn normalize_registry(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let mut url = reqwest::Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    if url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path().trim_end_matches('/')));
    }
    Some(url.to_string())
}

pub fn registry_from_npmrc(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('#')
                && !line.starts_with(';')
                && !line.starts_with('[')
        })
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim() == "registry")
        .filter_map(|(_, value)| {
            let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            normalize_registry(value)
        })
        .last()
}

/// `setting` 已在保存与加载时归一化，这里直接采用，不再解析。
pub fn resolve_registry(
    setting: Option<&str>,
    profile_npmrc: Option<&str>,
    user_npmrc: Option<&str>,
) -> String {
    setting
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .or_else(|| profile_npmrc.and_then(registry_from_npmrc))
        .or_else(|| user_npmrc.and_then(registry_from_npmrc))
        .unwrap_or_else(|| OFFICIAL_NPM_REGISTRY.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_registry_only_accepts_registry_roots() {
        assert_eq!(
            normalize_registry(" https://registry.npmmirror.com ").as_deref(),
            Some("https://registry.npmmirror.com/")
        );
        assert_eq!(
            normalize_registry("http://npm.corp.example/repository/npm").as_deref(),
            Some("http://npm.corp.example/repository/npm/")
        );
        for invalid in [
            "",
            "   ",
            "registry.npmjs.org",
            "ftp://registry.npmjs.org/",
            "https://registry.npmjs.org/?token=x",
            "https://registry.npmjs.org/#frag",
        ] {
            assert_eq!(normalize_registry(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn npmrc_registry_ignores_comments_and_keeps_the_last_value() {
        let text = "\
; registry=https://ignored.example/
# registry=https://ignored.example/
[install]
registry=https://first.example/
registry = \"https://second.example/repository/\"
//registry.example/:_authToken=secret
";
        assert_eq!(
            registry_from_npmrc(text).as_deref(),
            Some("https://second.example/repository/")
        );
        assert_eq!(
            registry_from_npmrc("; registry=https://ignored.example/\n"),
            None
        );
        assert_eq!(registry_from_npmrc("registry=not-a-url\n"), None);
    }

    #[test]
    fn resolve_registry_prefers_the_dialog_choice_then_pnpm_chain() {
        let profile = "registry=https://profile.example/\n";
        let user = "registry=https://user.example/\n";

        assert_eq!(
            resolve_registry(Some("https://dialog.example/"), Some(profile), Some(user)),
            "https://dialog.example/"
        );
        assert_eq!(
            resolve_registry(Some("  "), Some(profile), Some(user)),
            "https://profile.example/",
            "empty setting must fall through to the profile"
        );
        assert_eq!(
            resolve_registry(Some(""), Some(profile), Some(user)),
            "https://profile.example/",
            "empty string setting must fall through to the profile"
        );
        assert_eq!(
            resolve_registry(None, Some(profile), Some(user)),
            "https://profile.example/",
            "profile registry must win over the user registry"
        );
        assert_eq!(
            resolve_registry(None, Some("registry=not-a-url\n"), Some(user)),
            "https://user.example/",
            "invalid profile registry must fall through to the user"
        );
        assert_eq!(
            resolve_registry(None, Some(""), Some(user)),
            "https://user.example/",
            "empty profile registry must fall through to the user"
        );
        assert_eq!(
            resolve_registry(None, None, Some(user)),
            "https://user.example/"
        );
        assert_eq!(
            resolve_registry(None, None, Some("registry=\n")),
            OFFICIAL_NPM_REGISTRY,
            "empty user registry must fall back to npmjs"
        );
        assert_eq!(
            resolve_registry(None, Some("registry=not-a-url\n"), Some("registry=also-bad\n")),
            OFFICIAL_NPM_REGISTRY,
            "invalid registries at every layer must fall back to npmjs"
        );
        assert_eq!(
            resolve_registry(None, None, None),
            OFFICIAL_NPM_REGISTRY
        );
    }
}
