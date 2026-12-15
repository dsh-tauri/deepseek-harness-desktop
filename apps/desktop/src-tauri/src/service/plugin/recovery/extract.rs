//! 纯提取函数：从启动日志按错误特征正则提取插件引用与失败原因判别键。

use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

use super::super::install::{IncompatibleVersion, incompatible_versions};
use super::is_package_name;

pub(super) fn version_refusals(text: &str) -> Vec<IncompatibleVersion> {
    static CLI: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"^(?:dsh: installation rejected: |"#,
            r#"dsh: skipping profile bundle "([^"]+)": Error: |"#,
            r#"dsh: disabling profile plugin (?:row "[^"]*"|\S+): |Error: )?Plugin "#,
        ))
        .expect("literal")
    });
    let mut versions = Vec::new();
    for line in text.lines().map(str::trim) {
        let line = line
            .strip_prefix("[stderr] ")
            .unwrap_or(line)
            .trim_start_matches("INTERNAL_PLUGIN_INSTALL_FAILED: ");
        if let Some(payload) = line.strip_prefix("PLUGIN_VERSION_INCOMPATIBLE:") {
            if let Ok(items) = serde_json::from_str::<Vec<IncompatibleVersion>>(payload) {
                versions.extend(items);
            }
        } else if let Some(capture) = CLI.captures(line)
            && !line.contains("Exact-version exemption: active")
            && let Some(item) = incompatible_versions(line).into_iter().next()
            && capture
                .get(1)
                .is_none_or(|bundle| bundle.as_str() == item.name)
        {
            versions.push(item);
        }
    }
    versions.retain(|item| {
        item.name.trim() == item.name
            && is_package_name(&item.name)
            && semver::Version::parse(&item.version).is_ok()
            && semver::Version::parse(&item.runtime_version).is_ok()
    });
    versions
}

/// 插件引用提取模式（编译一次复用，避免每次 `detect` 都重新编译正则）。
static PLUGIN_REF_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // failed to apply/import loader entry <name> (<pkg>)
        r#"failed to (?:apply|import) loader entry[^\n]*\(([^)]+)\)"#,
        // cannot resolve profile bundle "<pkg>"
        r#"cannot resolve profile bundle\s+["']?([^"'\n]+)["']?"#,
        // profile bundle "<pkg>" declares no dsh.bundle
        r#"profile bundle\s+["']?([^"'\n]+)["']?\s+declares no dsh\.bundle"#,
        // plugin(s) failed to load: <pkg>
        r#"plugins? failed to load:\s*([A-Za-z0-9@/_.\-]+)"#,
        // 启动卡在等待服务：<pkg>: pending (waiting for service: <svc>)
        // （对齐 dsh-desktop harness-runtime.ts 的 extractPluginReferences pending 行；
        //  形如 `dsh-tauri-rightclick: pending (waiting for service: remote.session)`，
        //  此前因含冒号括号不被 is_package_name 接受而漏检）
        r#"([A-Za-z0-9@/_.\-]+):\s*pending\s*\(waiting for service:[^)]*\)"#,
        // 前端 boot 失败页的逐项状态行：<pkg>: failed / <pkg>: import failed (...)
        // （apply 抛错或入口导入失败时条目停在非 active 状态，文本与 pending 行同形）
        r#"([A-Za-z0-9@/_.\-]+):\s*(?:failed|import failed)"#,
    ]
    .iter()
    .map(|p| Regex::new(p).expect("static plugin ref pattern"))
    .collect()
});

/// 「Failed to load plugins」错误卡片定位（紧随其后的若干行通常是包名）。
static RE_FAILED_TO_LOAD_PLUGINS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^Failed to load plugins\s*$").expect("literal"));

/// 重复前缀路由（classify_reason 用）。
static RE_DUP_PREFIX_ROUTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"duplicate prefix route\s+["']([^"']+)["']"#).expect("literal"));

/// 从日志文本中提取插件引用（多个错误特征的正则，去重）。
pub(super) fn extract_plugin_refs(text: &str) -> Vec<String> {
    let mut refs = HashSet::new();
    for re in PLUGIN_REF_PATTERNS.iter() {
        for cap in re.captures_iter(text) {
            if let Some(m) = cap.get(1) {
                let cand = m.as_str().trim();
                if is_package_name(cand) {
                    refs.insert(cand.to_string());
                }
            }
        }
    }
    // 「Failed to load plugins」错误卡片：紧随其后的若干行通常是包名。
    for m in RE_FAILED_TO_LOAD_PLUGINS.find_iter(text) {
        let rest = &text[m.end()..];
        for line in rest.lines().take(12) {
            let cand = line.trim().trim_end_matches(['.', ',', ' ']);
            if is_package_name(cand) {
                refs.insert(cand.to_string());
            }
        }
    }
    refs.into_iter().collect()
}

pub(super) fn extract_duplicate_loader_entry(text: &str) -> Option<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"duplicate loader entry id:\s*["']?([^"'\s]+)["']?"#).expect("static regex")
    });
    RE.captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
}

pub(super) fn extract_slot_conflict(text: &str) -> Option<String> {
    static RE_SINGLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"single slot\s+["']([^"']+)["']\s+already has a registration"#)
            .expect("static regex")
    });
    static RE_UI: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"UI slot\s+["']([^"']+)["']\s+has duplicate registrations"#)
            .expect("static regex")
    });
    if let Some(c) = RE_SINGLE.captures(text) {
        return c.get(1).map(|m| m.as_str().trim().to_string());
    }
    RE_UI
        .captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
}

/// 对日志文本分类失败原因，返回（判别键, 动态详情）。
pub(super) fn classify_reason(text: &str) -> (String, String) {
    if let Some(c) = RE_DUP_PREFIX_ROUTE.captures(text) {
        let route = c.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        return ("duplicate_route".into(), route);
    }
    if let Some(entry) = extract_duplicate_loader_entry(text) {
        return ("duplicate_loader_entry".into(), entry);
    }
    if let Some(c) = PLUGIN_REF_PATTERNS[1].captures(text) {
        return (
            "cannot_resolve_bundle".into(),
            c.get(1).map(|m| m.as_str().to_string()).unwrap_or_default(),
        );
    }
    if text.contains("declares no dsh.bundle") {
        let pkg = extract_plugin_refs(text)
            .into_iter()
            .next()
            .unwrap_or_default();
        return ("no_dsh_bundle".into(), pkg);
    }
    if let Some(slot) = extract_slot_conflict(text) {
        return ("slot_conflict".into(), slot);
    }
    if text.contains("failed to import loader entry")
        || text.contains("failed to apply loader entry")
        || text.contains("did not activate")
    {
        return ("load_failed".into(), String::new());
    }
    ("unknown".into(), String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cannot_resolve_bundle_reuses_pattern_without_broadening_refs() {
        for (text, refs, reason, detail) in [
            (
                "cannot resolve profile bundle \"@scope/pkg\"",
                vec!["@scope/pkg"],
                "cannot_resolve_bundle",
                "@scope/pkg",
            ),
            (
                "cannot resolve profile bundle 'dsh-plugin'",
                vec!["dsh-plugin"],
                "cannot_resolve_bundle",
                "dsh-plugin",
            ),
            (
                "cannot resolve profile bundle foo/../../target",
                vec![],
                "cannot_resolve_bundle",
                "foo/../../target",
            ),
            ("cannot resolve profile bundle \"\"", vec![], "unknown", ""),
            (
                "cannot resolve profile bundle \"dsh-plugin\"\nduplicate loader entry id: alias",
                vec!["dsh-plugin"],
                "duplicate_loader_entry",
                "alias",
            ),
        ] {
            assert_eq!(extract_plugin_refs(text), refs, "{text}");
            assert_eq!(
                classify_reason(text),
                (reason.into(), detail.into()),
                "{text}"
            );
        }
    }

    #[test]
    fn extract_refs_from_failure_log() {
        let log = r#"
[stderr] failed to apply loader entry dshSidebarApi (@omdsh-dev/dsh-better-sidebar)
[stderr] cannot resolve profile bundle "dsh-web-ui-all"
"#;
        let refs = extract_plugin_refs(log);
        assert!(refs.contains(&"@omdsh-dev/dsh-better-sidebar".to_string()));
        assert!(refs.contains(&"dsh-web-ui-all".to_string()));
    }

    #[test]
    fn extract_refs_keeps_valid_official_leaf() {
        let log = r#"failed to import loader entry dshClientUi (@deepseek-ai/dsh-client-ui-chat)"#;
        let refs = extract_plugin_refs(log);

        assert_eq!(refs, vec!["@deepseek-ai/dsh-client-ui-chat"]);
    }

    #[test]
    fn extract_boot_card_keeps_valid_official_leaf() {
        let log = "Failed to load plugins\n@deepseek-ai/dsh-client-ui-chat\n";
        let refs = extract_plugin_refs(log);

        assert_eq!(refs, vec!["@deepseek-ai/dsh-client-ui-chat"]);
    }

    #[test]
    fn extract_refs_rejects_malformed_log_candidates() {
        let log = r#"
failed to apply loader entry badTraversal (foo/../../target)
cannot resolve profile bundle "@scope/pkg/extra"
profile bundle "@scope/.." declares no dsh.bundle
Failed to load plugins
@scope/.hidden
foo bar
"#;

        assert!(extract_plugin_refs(log).is_empty());
    }

    #[test]
    fn extract_refs_from_boot_card() {
        let log = "Failed to load plugins\ndsh-better-sidebar\n@scope/another\nAn unknown error occurred\n";
        let refs = extract_plugin_refs(log);
        assert!(refs.contains(&"dsh-better-sidebar".to_string()));
        assert!(refs.contains(&"@scope/another".to_string()));
        // 非包名行不应被当作插件引用
        assert!(!refs.iter().any(|r| r.contains("unknown")));
    }

    #[test]
    fn extract_refs_from_pending_service_line() {
        // 用户报告的真实失败行：含冒号括号，旧逻辑 is_package_name 无法接受
        let log = "Failed to load plugins\nweb boot: 1 entry did not activate\ndsh-tauri-rightclick: pending (waiting for service: remote.session)\n";
        let refs = extract_plugin_refs(log);
        assert_eq!(refs, vec!["dsh-tauri-rightclick"]);
    }

    #[test]
    fn extract_refs_from_pending_service_line_with_scope() {
        let log = "@scope/dsh-plugin-x: pending (waiting for service: uiRenderer)\n";
        let refs = extract_plugin_refs(log);
        assert_eq!(refs, vec!["@scope/dsh-plugin-x"]);
    }

    #[test]
    fn extract_refs_rejects_malformed_pending_line() {
        // 缺 waiting for service 结构 → 不命中（防普通文本误报）
        let log = "dsh-tauri-rightclick: pending (waiting for nothing)\n";
        assert!(extract_plugin_refs(log).is_empty());
        let log2 = "some package: pending without parentheses\n";
        assert!(extract_plugin_refs(log2).is_empty());
    }

    #[test]
    fn extract_refs_from_boot_entry_state_line() {
        // 用户报告的真实失败文本：桌面端把 boot 失败页压成单行后上报，
        // 卡片标题不再独占一行，逐项状态行仍保留 `<name>: failed`。
        let log = "Failed to load plugins dsh-office-kit web boot: 1 entry did not activate dsh-office-kit: failed";
        assert_eq!(extract_plugin_refs(log), vec!["dsh-office-kit"]);
        assert_eq!(classify_reason(log).0, "load_failed");

        let import_failed = "web boot: 1 entry did not activate\n@scope/dsh-plugin-x: import failed (see console for the import error)\n";
        assert_eq!(
            extract_plugin_refs(import_failed),
            vec!["@scope/dsh-plugin-x"]
        );
    }

    #[test]
    fn extract_duplicate_and_slot() {
        let route_log = r#"duplicate prefix route "/sidebar/api""#;
        assert_eq!(classify_reason(route_log).0, "duplicate_route");
        let entry_log = "duplicate loader entry id: \"dshSidebarApi\"";
        assert_eq!(
            extract_duplicate_loader_entry(entry_log).as_deref(),
            Some("dshSidebarApi")
        );
        let slot_log = r#"single slot "sidebar" already has a registration"#;
        assert_eq!(extract_slot_conflict(slot_log).as_deref(), Some("sidebar"));
    }
}
