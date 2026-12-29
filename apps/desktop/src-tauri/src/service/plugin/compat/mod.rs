mod range;

use std::collections::BTreeMap;

use semver::Version;
use serde::{Deserialize, Serialize};

pub const DSH_PACKAGE: &str = "@deepseek-ai/dsh";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInspect {
    pub spec: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub compatible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirements: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Unconstrained,
    Compatible,
    Incompatible(BTreeMap<String, String>),
    Invalid(String),
    UnknownRuntime,
}

pub fn is_dsh_package(name: &str) -> bool {
    name == DSH_PACKAGE || name.starts_with("@deepseek-ai/dsh-")
}

pub fn is_deprecated(manifest: &serde_json::Value) -> bool {
    manifest
        .get("deprecated")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|message| !message.is_empty())
}

fn parse_runtime(raw: &str) -> Option<Version> {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let version = Version::parse(trimmed).ok()?;
    if version.major > range::MAX_SAFE_INTEGER
        || version.minor > range::MAX_SAFE_INTEGER
        || version.patch > range::MAX_SAFE_INTEGER
    {
        return None;
    }
    Some(version)
}

fn satisfies_range(version: &Version, raw: &str) -> bool {
    range::parse_range(raw).is_some_and(|sets| range::matches(&sets, version))
}

pub fn range_matches(raw: &str, runtime: &str) -> Option<bool> {
    let version = parse_runtime(runtime)?;
    let sets = range::parse_range(raw)?;
    Some(range::matches(&sets, &version))
}

pub fn evaluate_manifest(manifest: &serde_json::Value, runtime: &str) -> Verdict {
    let Some(version) = parse_runtime(runtime) else {
        return Verdict::UnknownRuntime;
    };
    let Some(fields) = manifest.as_object() else {
        return Verdict::Invalid("manifest must be an object".to_string());
    };
    let engines = match fields.get("engines") {
        None => None,
        Some(serde_json::Value::Object(map)) => Some(map),
        Some(_) => return Verdict::Invalid("engines must be an object".to_string()),
    };
    if let Some(raw) = engines.and_then(|map| map.get("dsh")) {
        let Some(declared) = raw.as_str() else {
            return Verdict::Invalid("engines.dsh must be a string".to_string());
        };
        if satisfies_range(&version, declared) {
            return Verdict::Compatible;
        }
        let mut unmet = BTreeMap::new();
        unmet.insert("engines.dsh".to_string(), declared.to_string());
        return Verdict::Incompatible(unmet);
    }
    let Some(raw_peers) = fields.get("peerDependencies") else {
        return Verdict::Unconstrained;
    };
    let Some(peers) = raw_peers.as_object() else {
        return Verdict::Invalid("peerDependencies must be an object".to_string());
    };
    let mut declared = false;
    let mut unmet = BTreeMap::new();
    for (name, raw) in peers {
        if !is_dsh_package(name) {
            continue;
        }
        let Some(declared_range) = raw.as_str() else {
            return Verdict::Invalid(format!("peerDependencies[{name}] must be a string"));
        };
        declared = true;
        let satisfied = matches!(
            declared_range,
            "workspace:^" | "workspace:~" | "workspace:*"
        ) || satisfies_range(&version, declared_range);
        if !satisfied {
            unmet.insert(name.clone(), declared_range.to_string());
        }
    }
    if !unmet.is_empty() {
        Verdict::Incompatible(unmet)
    } else if declared {
        Verdict::Compatible
    } else {
        Verdict::Unconstrained
    }
}

fn installable(manifest: &serde_json::Value, runtime: &str) -> bool {
    matches!(
        evaluate_manifest(manifest, runtime),
        Verdict::Compatible | Verdict::Unconstrained
    )
}

fn legacy_dependency_evidence(manifest: &serde_json::Value, runtime: &str) -> bool {
    let Some(dependencies) = manifest
        .get("dependencies")
        .and_then(|value| value.as_object())
    else {
        return false;
    };
    let mut declared = false;
    for (name, raw) in dependencies {
        if !is_dsh_package(name) {
            continue;
        }
        let Some(range) = raw.as_str() else {
            return false;
        };
        declared = true;
        if range_matches(range, runtime) != Some(true) {
            return false;
        }
    }
    declared
}

pub fn compatible_for_upgrade(manifest: &serde_json::Value, runtime: &str) -> bool {
    match evaluate_manifest(manifest, runtime) {
        Verdict::Compatible => true,
        Verdict::Unconstrained => legacy_dependency_evidence(manifest, runtime),
        _ => false,
    }
}

pub(super) fn install_version(registry: &serde_json::Value, runtime: &str) -> Option<String> {
    parse_runtime(runtime)?;
    let versions = registry.get("versions")?.as_object()?;
    versions
        .iter()
        .filter_map(|(raw, manifest)| {
            let version = Version::parse(raw).ok()?;
            if is_deprecated(manifest) || !installable(manifest, runtime) {
                return None;
            }
            Some(version)
        })
        .max_by(|left, right| left.cmp_precedence(right))
        .map(|version| version.to_string())
}

pub(super) fn recovery_upgrade(
    registry: &serde_json::Value,
    runtime: &str,
    installed: &Version,
) -> Option<Version> {
    parse_runtime(runtime)?;
    let versions = registry.get("versions")?.as_object()?;
    versions
        .iter()
        .filter_map(|(raw, manifest)| {
            let version = Version::parse(raw).ok()?;
            if version.cmp_precedence(installed) != std::cmp::Ordering::Greater
                || is_deprecated(manifest)
            {
                return None;
            }
            if !compatible_for_upgrade(manifest, runtime) {
                return None;
            }
            Some(version)
        })
        .max_by(|left, right| left.cmp_precedence(right))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn official_plugin_manifest_is_compatible_with_newer_04_core() {
        let manifest = json!({
            "name": "dsh-unified-provider",
            "version": "0.1.1",
            "engines": { "dsh": "^0.4.0-rc.2", "node": "^24.22.3 || >=26.13.1" },
            "peerDependencies": { "@deepseek-ai/dsh": "^0.4.0-rc.2" },
            "dependencies": { "@deepseek-ai/dsh-experimental-speech-to-text": "0.4.0-rc.1" }
        });
        assert_eq!(
            evaluate_manifest(&manifest, "0.4.0-rc.3"),
            Verdict::Compatible
        );

        match evaluate_manifest(&manifest, "0.4.0-rc.1") {
            Verdict::Incompatible(unmet) => {
                assert_eq!(unmet.len(), 1);
                assert_eq!(
                    unmet.get("engines.dsh").map(String::as_str),
                    Some("^0.4.0-rc.2")
                );
            }
            other => panic!("expected engines.dsh mismatch, got {other:?}"),
        }
    }

    #[test]
    fn engines_dsh_decides_alone_and_ignores_peers() {
        let manifest = json!({
            "engines": { "dsh": "^0.4.0-rc.2" },
            "peerDependencies": { "@deepseek-ai/dsh": "^0.5.0", "@deepseek-ai/dsh-tools": "0.5.0" }
        });
        assert_eq!(
            evaluate_manifest(&manifest, "0.4.0-rc.3"),
            Verdict::Compatible
        );

        let blocked = json!({
            "engines": { "dsh": "^0.5.0" },
            "peerDependencies": { "@deepseek-ai/dsh": "^0.5.0-rc.1" }
        });
        match evaluate_manifest(&blocked, "0.4.0-rc.1") {
            Verdict::Incompatible(unmet) => {
                assert_eq!(unmet.len(), 1);
                assert_eq!(unmet.get("engines.dsh").map(String::as_str), Some("^0.5.0"));
            }
            other => panic!("expected engines.dsh refusal, got {other:?}"),
        }
    }

    #[test]
    fn dsh_peers_decide_without_engines_and_dependencies_never_count() {
        let manifest = json!({
            "peerDependencies": {
                "@deepseek-ai/dsh": "^0.4.0-rc.2",
                "@deepseek-ai/dsh-tools": "^0.5.0",
                "@deepseek-ai/cordis": "^9.0.0"
            },
            "dependencies": { "@deepseek-ai/dsh-experimental-speech-to-text": "0.4.0-rc.1" }
        });
        match evaluate_manifest(&manifest, "0.4.0-rc.3") {
            Verdict::Incompatible(unmet) => {
                assert_eq!(unmet.len(), 1);
                assert_eq!(
                    unmet.get("@deepseek-ai/dsh-tools").map(String::as_str),
                    Some("^0.5.0")
                );
            }
            other => panic!("expected peer mismatch, got {other:?}"),
        }

        let dependency_only = json!({
            "dependencies": {
                "@deepseek-ai/dsh": "0.1.0",
                "@deepseek-ai/dsh-llm": "0.1.0"
            }
        });
        assert_eq!(
            evaluate_manifest(&dependency_only, "0.4.0-rc.1"),
            Verdict::Unconstrained
        );
    }

    #[test]
    fn workspace_peers_only_treat_the_three_wildcards_as_current_runtime() {
        for wildcard in ["workspace:^", "workspace:~", "workspace:*"] {
            let manifest = json!({ "peerDependencies": { "@deepseek-ai/dsh": wildcard } });
            assert_eq!(
                evaluate_manifest(&manifest, "0.4.0-rc.1"),
                Verdict::Compatible,
                "{wildcard}"
            );
        }
        let pinned = json!({ "peerDependencies": { "@deepseek-ai/dsh": "workspace:^0.4.0" } });
        assert!(matches!(
            evaluate_manifest(&pinned, "0.4.0-rc.3"),
            Verdict::Incompatible(_)
        ));
        let engines = json!({ "engines": { "dsh": "workspace:*" } });
        assert!(matches!(
            evaluate_manifest(&engines, "0.4.0-rc.3"),
            Verdict::Incompatible(_)
        ));
    }

    #[test]
    fn invalid_ranges_and_malformed_requirement_fields_do_not_fail_open() {
        let bad_range = json!({ "engines": { "dsh": "not a range" } });
        match evaluate_manifest(&bad_range, "0.4.0-rc.1") {
            Verdict::Incompatible(unmet) => {
                assert_eq!(
                    unmet.get("engines.dsh").map(String::as_str),
                    Some("not a range")
                );
            }
            other => panic!("expected invalid range refusal, got {other:?}"),
        }
        let bad_peer = json!({ "peerDependencies": { "@deepseek-ai/dsh": "garbage" } });
        assert!(matches!(
            evaluate_manifest(&bad_peer, "0.4.0-rc.1"),
            Verdict::Incompatible(_)
        ));

        for manifest in [
            json!({ "engines": "dsh" }),
            json!({ "engines": { "dsh": true } }),
            json!({ "peerDependencies": [] }),
            json!({ "peerDependencies": { "@deepseek-ai/dsh": 4 } }),
            json!([]),
            json!("text"),
        ] {
            assert!(
                matches!(
                    evaluate_manifest(&manifest, "0.4.0-rc.1"),
                    Verdict::Invalid(_)
                ),
                "{manifest}"
            );
        }
        let engines_without_dsh = json!({ "engines": { "node": ">=24" }, "peerDependencies": { "@deepseek-ai/dsh": "^0.4.0-rc.2" } });
        assert_eq!(
            evaluate_manifest(&engines_without_dsh, "0.4.0-rc.3"),
            Verdict::Compatible
        );
        let unconstrained = json!({ "peerDependencies": { "@deepseek-ai/cordis": "^9.0.0" } });
        assert_eq!(
            evaluate_manifest(&unconstrained, "0.4.0-rc.1"),
            Verdict::Unconstrained
        );
        assert_eq!(
            evaluate_manifest(&json!({}), "0.4.0-rc.1"),
            Verdict::Unconstrained
        );
    }

    #[test]
    fn unknown_runtime_is_not_judged() {
        let manifest = json!({ "engines": { "dsh": "*" } });
        assert_eq!(
            evaluate_manifest(&manifest, "unknown"),
            Verdict::UnknownRuntime
        );
        assert_eq!(
            evaluate_manifest(&manifest, "^0.4.0"),
            Verdict::UnknownRuntime
        );
        assert_eq!(range_matches("^0.4.0", "not-a-version"), None);
        assert_eq!(range_matches("garbage", "0.4.0-rc.1"), None);
    }

    #[test]
    fn recovery_selects_highest_officially_compatible_upgrade_not_latest_tag() {
        let registry = json!({"versions": {
            "1.1.0": {"peerDependencies": {"@deepseek-ai/dsh": "^0.4.0-rc.1"}},
            "1.2.0": {"engines": {"dsh": ">=0.4.0-rc.1 <0.4.0"}},
            "1.3.0": {"engines": {"dsh": "^0.5.0"}, "peerDependencies": {"@deepseek-ai/dsh": "*"}},
            "1.4.0": {"engines": {"dsh": "*"}, "peerDependencies": {"@deepseek-ai/dsh-base": "^0.5.0"}},
            "1.5.0": {"engines": {"dsh": "broken"}},
            "1.6.0": {"peerDependencies": {"@deepseek-ai/dsh": "broken"}},
            "1.7.0": {"engines": {"dsh": "*"}, "deprecated": "removed"},
            "1.8.0": {"dependencies": {"@deepseek-ai/dsh": "^0.5.0"}, "peerDependencies": {"@deepseek-ai/dsh": "*"}},
            "1.9.0": {"engines": {"dsh": "*"}, "dependencies": {"@deepseek-ai/dsh": null}},
            "2.0.0": {}
        }});
        let current = Version::parse("1.0.0").unwrap();
        let target = recovery_upgrade(&registry, "0.4.0-alpha.1", &current).unwrap();
        assert_eq!(target.to_string(), "1.9.0");
        assert_eq!(recovery_upgrade(&registry, "0.4.0-alpha.1", &target), None);
        assert_eq!(recovery_upgrade(&registry, "unknown", &current), None);
    }

    #[test]
    fn install_version_picks_highest_compatible_version_not_latest_tag() {
        let registry = json!({
            "dist-tags": {"latest": "0.2.1-alpha.2", "next": "0.4.0-alpha.1"},
            "versions": {
                "0.2.1-alpha.2": {"peerDependencies": {
                    "@deepseek-ai/dsh-tools": "0.2.1-alpha.2",
                    "@deepseek-ai/dsh-experimental-worktree": "0.2.1-alpha.2"
                }},
                "0.4.0-rc.1": {"peerDependencies": {
                    "@deepseek-ai/dsh-tools": "0.4.0-rc.1",
                    "@deepseek-ai/dsh-experimental-worktree": "0.4.0-rc.1",
                    "@deepseek-ai/cordis": "~9.0.0"
                }},
                "0.4.0-alpha.1": {"peerDependencies": {
                    "@deepseek-ai/dsh-tools": "0.4.0-alpha.1",
                    "@deepseek-ai/dsh-experimental-worktree": "0.4.0-alpha.1"
                }}
            }
        });

        assert_eq!(
            install_version(&registry, "0.4.0-rc.1").as_deref(),
            Some("0.4.0-rc.1")
        );
    }

    #[test]
    fn install_version_uses_engines_first_and_ignores_dependencies() {
        let registry = json!({"versions": {
            "1.0.0": {"engines": {"dsh": "^0.4.0-rc.1"}},
            "1.1.0": {"dependencies": {"@deepseek-ai/dsh-llm": "^0.5.0"}},
            "1.2.0": {"engines": {"dsh": "^0.5.0"}, "peerDependencies": {"@deepseek-ai/dsh": "^0.4.0-rc.1"}},
            "1.3.0": {"peerDependencies": {"@deepseek-ai/dsh-fs": "0.4.0-rc.1"}}
        }});
        assert_eq!(
            install_version(&registry, "0.4.0-alpha.1").as_deref(),
            Some("1.1.0")
        );
        assert_eq!(
            install_version(&registry, "0.5.0").as_deref(),
            Some("1.2.0")
        );
    }

    #[test]
    fn install_version_keeps_unconstrained_versions_eligible() {
        let registry = json!({"versions": {
            "1.0.0": {"dependencies": {"zod": "^4.0.0"}},
            "2.0.0": {"peerDependencies": {"@deepseek-ai/cordis": "~4.2.0"}},
            "3.0.0": {"deprecated": "removed"}
        }});

        assert_eq!(
            install_version(&registry, "0.4.0-rc.1").as_deref(),
            Some("2.0.0")
        );
    }

    #[test]
    fn install_version_returns_none_when_no_version_is_compatible() {
        let registry = json!({"versions": {
            "1.0.0": {"engines": {"dsh": "^0.2.0"}},
            "2.0.0": {"peerDependencies": {"@deepseek-ai/dsh": "^0.5.0"}}
        }});

        assert_eq!(install_version(&registry, "0.4.0-rc.1"), None);
        assert_eq!(
            install_version(&json!({"versions": {}}), "0.4.0-rc.1"),
            None
        );
        assert_eq!(install_version(&json!({}), "0.4.0-rc.1"), None);
        assert_eq!(install_version(&registry, "unknown"), None);
    }

    #[test]
    fn install_version_treats_invalid_requirement_ranges_as_incompatible() {
        let registry = json!({"versions": {
            "1.0.0": {"engines": {"dsh": "not-a-range"}},
            "1.1.0": {"peerDependencies": {"@deepseek-ai/dsh-tools": "not-a-range"}},
            "1.2.0": {"engines": {"dsh": "^0.4.0-rc.1"}, "peerDependencies": {"@deepseek-ai/dsh-tools": "not-a-range"}}
        }});

        assert_eq!(
            install_version(&registry, "0.4.0-rc.1").as_deref(),
            Some("1.2.0")
        );
    }

    #[test]
    fn install_version_rejects_malformed_ranges_and_accepts_wildcard_prerelease() {
        for range in [
            "1.2.3+",
            "0.3-beta",
            "0.4.0 - 0.4.0 <0.5.0",
            ">",
            "==0.4.0-rc.1",
            "v=0.4.0-rc.1",
        ] {
            let registry = json!({"versions": {
                "0.9.0": {"engines": {"dsh": "^0.4.0-rc.1"}},
                "1.0.0": {"engines": {"dsh": range}}
            }});
            assert_eq!(
                install_version(&registry, "0.4.0-rc.1").as_deref(),
                Some("0.9.0"),
                "{range:?} must not be selected over a valid version"
            );
        }
        let registry = json!({"versions": {
            "0.9.0": {"engines": {"dsh": "0.3.x-rc.1"}},
            "1.0.0": {"engines": {"dsh": "0.4.0-rc.1+build.1"}}
        }});
        assert_eq!(
            install_version(&registry, "0.4.0-rc.1").as_deref(),
            Some("1.0.0")
        );
    }

    #[test]
    fn upgrade_paths_keep_dependency_only_evidence_without_accepting_empty_manifests() {
        let matching = json!({
            "dependencies": {
                "@deepseek-ai/dsh-llm": "^0.4.0-rc.1",
                "zod": "^4.0.0"
            }
        });
        assert_eq!(
            evaluate_manifest(&matching, "0.4.0-rc.1"),
            Verdict::Unconstrained
        );
        assert!(compatible_for_upgrade(&matching, "0.4.0-rc.1"));
        assert!(!compatible_for_upgrade(
            &json!({"dependencies": {"@deepseek-ai/dsh-llm": "^0.5.0"}}),
            "0.4.0-rc.1"
        ));
        assert!(!compatible_for_upgrade(&json!({}), "0.4.0-rc.1"));
        assert!(!compatible_for_upgrade(
            &json!({"dependencies": {"zod": "^4.0.0"}}),
            "0.4.0-rc.1"
        ));
        assert!(compatible_for_upgrade(
            &json!({
                "engines": {"dsh": "^0.4.0-rc.1"},
                "dependencies": {"@deepseek-ai/dsh-llm": "^0.5.0"}
            }),
            "0.4.0-rc.1"
        ));

        let registry = json!({"versions": {
            "1.0.0": {"dependencies": {"@deepseek-ai/dsh-llm": "^0.4.0-rc.1"}},
            "1.1.0": {"dependencies": {"@deepseek-ai/dsh-llm": "^0.5.0"}},
            "1.2.0": {"deprecated": "removed", "dependencies": {"@deepseek-ai/dsh-llm": "^0.4.0-rc.1"}}
        }});
        let current = Version::parse("0.9.0").unwrap();
        assert_eq!(
            recovery_upgrade(&registry, "0.4.0-rc.1", &current).map(|v| v.to_string()),
            Some("1.0.0".to_string())
        );
    }

    #[test]
    fn numeric_components_must_fit_node_safe_integer() {
        let max = "9007199254740991";
        let over = "9007199254740992";
        let max_version = format!("{max}.0.0");
        assert_eq!(range_matches(&max_version, &max_version), Some(true));
        assert_eq!(range_matches(&format!("{max}.0"), &max_version), Some(true));
        assert_eq!(
            range_matches(&format!("~{max}.0"), &max_version),
            Some(true)
        );
        assert_eq!(range_matches(&format!(">={max}"), &max_version), Some(true));
        assert_eq!(
            range_matches(&format!("{max}.0.0 - {max}.0.0"), &max_version),
            Some(true)
        );
        for range in [
            format!("{over}.0.0"),
            format!("0.{over}.0"),
            format!("0.0.{over}"),
            format!("^{max}.0.0"),
            format!("{max}.x"),
            format!("<={max}"),
            format!("~{max}"),
        ] {
            assert!(
                range_matches(&range, "0.4.0-rc.1").is_none(),
                "{range:?} must be rejected"
            );
        }
        assert_eq!(range_matches("*", &format!("{over}.0.0")), None);
        assert_eq!(
            evaluate_manifest(&json!({"engines": {"dsh": "*"}}), &format!("{over}.0.0")),
            Verdict::UnknownRuntime
        );
    }

    #[test]
    fn empty_deprecated_message_does_not_hide_a_candidate() {
        assert!(!is_deprecated(&json!({"deprecated": ""})));
        assert!(!is_deprecated(&json!({})));
        assert!(is_deprecated(&json!({"deprecated": "removed"})));
        let registry = json!({"versions": {
            "1.0.0": {"engines": {"dsh": "^0.4.0-rc.1"}, "deprecated": ""},
            "1.1.0": {"engines": {"dsh": "^0.4.0-rc.1"}, "deprecated": "removed"}
        }});
        assert_eq!(
            install_version(&registry, "0.4.0-rc.1").as_deref(),
            Some("1.0.0")
        );
        let current = Version::parse("0.9.0").unwrap();
        assert_eq!(
            recovery_upgrade(&registry, "0.4.0-rc.1", &current).map(|v| v.to_string()),
            Some("1.0.0".to_string())
        );
    }

    #[test]
    fn prerelease_ranges_and_alternatives_are_supported() {
        assert_eq!(range_matches("^0.1.7-rc.1", "0.1.7-rc.2"), Some(true));
        assert_eq!(range_matches("^0.1.7-rc.1", "0.1.8-rc.1"), Some(true));
        assert_eq!(range_matches("^0.2.0-rc.1", "0.2.1-rc.1"), Some(true));
        assert_eq!(range_matches("^0.1.7", "0.1.7-rc.1"), Some(false));
        assert_eq!(range_matches("^1.0.0 || ^0.2.0", "0.2.3"), Some(true));
        assert_eq!(range_matches("^1.0.0 || ^0.4.0", "0.2.3"), Some(false));
        assert_eq!(range_matches(">=0.1.0 <0.4.0", "0.2.0"), Some(true));
        assert_eq!(range_matches("0.2.0", "0.2.0"), Some(true));
        assert_eq!(range_matches("0.2.0", "0.2.5"), Some(false));
        assert_eq!(range_matches("=0.2.0", "0.2.5"), Some(false));
        assert_eq!(range_matches("^0.2.0", "0.2.5"), Some(true));
    }

    #[test]
    fn dsh_package_family_detection_matches_official_names() {
        assert!(is_dsh_package("@deepseek-ai/dsh"));
        assert!(is_dsh_package("@deepseek-ai/dsh-llm"));
        assert!(!is_dsh_package("@deepseek-ai/dshx"));
        assert!(!is_dsh_package("dshmarket"));
    }

    #[test]
    fn inspect_payload_exposes_runtime_and_unmet_requirements_in_camel_case() {
        let inspect = PluginInspect {
            spec: "dsh-a@1.0.0".to_string(),
            name: Some("dsh-a".to_string()),
            version: Some("1.0.0".to_string()),
            compatible: Some(false),
            runtime_version: Some("0.4.0-rc.1".to_string()),
            requirements: Some(BTreeMap::from([(
                "engines.dsh".to_string(),
                "^0.5.0".to_string(),
            )])),
            problem: None,
        };
        let json = serde_json::to_value(&inspect).unwrap();
        assert_eq!(json["compatible"], false);
        assert_eq!(json["runtimeVersion"], "0.4.0-rc.1");
        assert_eq!(json["requirements"]["engines.dsh"], "^0.5.0");
        assert!(json.get("runtime_version").is_none());
        assert!(json.get("problem").is_none());
    }
}
