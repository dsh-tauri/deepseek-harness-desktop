//! 内置插件入口的离线落盘兜底：pnpm 的 `link:` 安装路径失败时，改由桌面端自己
//! 建立 `node_modules/<name>` 目录链接并补齐 profile 清单。
//!
//! 为什么需要：pnpm 安装 `link:` 依赖的最后一步是「建好目录链接后立刻回读
//! `package.json`」，该回读在部分 Windows 环境**恒定**失败——libuv 报
//! `UV_UNKNOWN`（退出码 -4094，输出含 `UNKNOWN: unknown error, open
//! '<profile>/node_modules/<name>/package.json'`）。issue #264 把它当作瞬时
//! 态（重解析点落定 / 杀软扫新路径）用重试覆盖，但实时防护、云盘或重解析点
//! 过滤驱动一旦稳定拦下该回读，重试就永远无法越过：`link:` 依赖不落盘 →
//! 下次启动又判 `dep_ok=false` 重装 → 应用每次都卡在 Plugin installation 阶段。
//!
//! 兜底之所以成立：链接本身由桌面端的目录链接实现建立（无特权 junction 回退，
//! 与 pnpm 生成的布局一致），**不需要 pnpm 回读**；可读性由本进程核验。清单
//! 的 `dependencies` 与 `dsh.profile.bundles` 写成与 pnpm 成功安装一致的值，
//! 保证 loader 能解析并加载插件。唯一不做的是 `pnpm-lock.yaml` 的 importers
//! 条目，由下一次用户安装插件时 pnpm 自行补齐。

use std::path::{Path, PathBuf};

use super::manifest::{
    dep_matches_spec, internal_plugin_entry_is_ready, remove_stale_plugin_entry,
    write_profile_manifest,
};
use super::super::process::acquire_plugin_writer_lock;

/// 一个待自建的内置插件入口（`spec` 为写入清单的 `link:` 依赖值）。
#[derive(Clone)]
pub(super) struct OfflineLink {
    pub id: String,
    pub name: String,
    pub spec: String,
    pub bundled: PathBuf,
    pub entry: PathBuf,
}

/// 强制重建全部入口链接并写回清单；任一入口不可读即整体失败。
///
/// 强制重建（而不是复用既有入口）是必须的：既有入口可能正是 pnpm 建好后无法
/// 回读的那一个，保留它等于把同一失败带进下一轮启动。
pub(super) fn materialize_links(profile: &Path, links: &[OfflineLink]) -> Result<(), String> {
    let _writer_lock = acquire_plugin_writer_lock(profile).map_err(|error| {
        format!("INTERNAL_PLUGIN_OFFLINE_MANIFEST_LOCK_FAILED: {error}")
    })?;
    let node_modules = profile.join("node_modules");
    std::fs::create_dir_all(&node_modules).map_err(|e| {
        format!(
            "INTERNAL_PLUGIN_OFFLINE_MKDIR_FAILED: {}: {e}",
            node_modules.display()
        )
    })?;

    let manifest_path = profile.join("package.json");
    let raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
        format!(
            "INTERNAL_PLUGIN_OFFLINE_MANIFEST_READ_FAILED: {}: {e}",
            manifest_path.display()
        )
    })?;
    let mut manifest: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("INTERNAL_PLUGIN_OFFLINE_MANIFEST_PARSE_FAILED: {e}"))?;

    let mut failures = Vec::new();
    let mut materialized: Vec<OfflineLink> = Vec::new();
    for link in links {
        if let Some(spec) = manifest
            .get("dependencies")
            .and_then(|dependencies| dependencies.get(&link.name))
            .and_then(serde_json::Value::as_str)
            && !dep_matches_spec(spec, &link.spec)
        {
            log::warn!(
                "INTERNAL_PLUGIN_OFFLINE_LINK_SKIPPED: {} 的依赖已指向其它来源: {spec}",
                link.id
            );
            continue;
        }
        let already_ready_bundled = internal_plugin_entry_is_ready(&link.entry)
            && directories_match(&link.entry, &link.bundled);
        if !already_ready_bundled {
            if let Err(e) = remove_stale_plugin_entry(&link.entry) {
                failures.push(format!("{}: 清理旧入口失败 {e}", link.id));
                continue;
            }
            // 预设显式声明 scoped `package`（如 `@scope/name`）时入口位于
            // `node_modules/@scope/name`：父目录不存在会直接让建链失败，先补齐。
            if let Some(parent) = link.entry.parent()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                failures.push(format!(
                    "{}: 建立入口父目录失败 {}: {e}",
                    link.id,
                    parent.display()
                ));
                continue;
            }
            if let Err(e) = crate::service::core::create_directory_link(&link.bundled, &link.entry) {
                failures.push(format!(
                    "{}: 建立链接失败 {} -> {}: {e}",
                    link.id,
                    link.entry.display(),
                    link.bundled.display()
                ));
                continue;
            }
            if !internal_plugin_entry_is_ready(&link.entry) {
                failures.push(format!(
                    "{}: 自建链接后仍不可读 {}",
                    link.id,
                    link.entry.display()
                ));
                continue;
            }
        }
        materialized.push(link.clone());
    }
    if !failures.is_empty() {
        return Err(format!(
            "INTERNAL_PLUGIN_OFFLINE_LINK_FAILED: {}",
            failures.join("; ")
        ));
    }

    if !materialized.is_empty() {
        upsert_manifest(&mut manifest, &materialized)?;
        write_profile_manifest(&manifest_path, &manifest)?;
        log::warn!(
            "INTERNAL_PLUGIN_OFFLINE_LINK_OK: materialized {} internal plugin links without pnpm",
            materialized.len()
        );
    }
    Ok(())
}

fn directories_match(entry: &Path, bundled: &Path) -> bool {
    let normalize = |path: &Path| {
        dunce::canonicalize(path).ok().map(|path| {
            dunce::simplified(&path)
                .to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_string()
        })
    };
    let (Some(entry), Some(bundled)) = (normalize(entry), normalize(bundled)) else {
        return false;
    };
    if cfg!(windows) {
        entry.eq_ignore_ascii_case(&bundled)
    } else {
        entry == bundled
    }
}

/// 把 `dependencies` 与 `dsh.profile.bundles` 写成与 pnpm 成功安装等价的形态，
/// 只增改本次的包名，绝不触碰用户的其它依赖与 bundle 顺序。
fn upsert_manifest(manifest: &mut serde_json::Value, links: &[OfflineLink]) -> Result<(), String> {
    let object = manifest.as_object_mut().ok_or_else(|| {
        "INTERNAL_PLUGIN_OFFLINE_MANIFEST_INVALID: profile package.json is not an object"
            .to_string()
    })?;

    let dependencies = object
        .entry("dependencies".to_string())
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            "INTERNAL_PLUGIN_OFFLINE_MANIFEST_INVALID: dependencies is not an object".to_string()
        })?;
    for link in links {
        dependencies.insert(
            link.name.clone(),
            serde_json::Value::String(link.spec.clone()),
        );
    }

    let dsh = object
        .entry("dsh".to_string())
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            "INTERNAL_PLUGIN_OFFLINE_MANIFEST_INVALID: dsh is not an object".to_string()
        })?;
    let profile = dsh
        .entry("profile".to_string())
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            "INTERNAL_PLUGIN_OFFLINE_MANIFEST_INVALID: dsh.profile is not an object".to_string()
        })?;
    let bundles = profile
        .entry("bundles".to_string())
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .ok_or_else(|| {
            "INTERNAL_PLUGIN_OFFLINE_MANIFEST_INVALID: dsh.profile.bundles is not an array"
                .to_string()
        })?;
    for link in links {
        if !bundles
            .iter()
            .any(|bundle| bundle.as_str() == Some(link.name.as_str()))
        {
            bundles.push(serde_json::Value::String(link.name.clone()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::plugin::preset::bundled_dep_spec;

    fn tmp_root(label: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("dsh-offline-link-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// 造一个「捆绑源目录 + profile」的最小现场：源目录含可读 package.json。
    fn fixture(label: &str, names: &[&str]) -> (PathBuf, PathBuf, Vec<OfflineLink>) {
        let root = tmp_root(label);
        let profile = root.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(
            profile.join("package.json"),
            r#"{
  "name": "dsh-profile-tauri",
  "private": true,
  "dependencies": { "dshmarket": "github:dsh-market/dshmarket" },
  "dsh": { "profile": { "bundles": ["@deepseek-ai/dsh-base", "dshmarket"] } }
}"#,
        )
        .unwrap();

        let mut links = Vec::new();
        for name in names {
            let bundled = root.join("resources").join("node_modules").join(name);
            std::fs::create_dir_all(&bundled).unwrap();
            std::fs::write(
                bundled.join("package.json"),
                format!(r#"{{"name":"{name}"}}"#),
            )
            .unwrap();
            links.push(OfflineLink {
                id: (*name).to_string(),
                name: (*name).to_string(),
                spec: bundled_dep_spec(&bundled),
                bundled,
                entry: profile.join("node_modules").join(name),
            });
        }
        (root, profile, links)
    }

    fn manifest(profile: &Path) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(profile.join("package.json")).unwrap())
            .unwrap()
    }

    #[test]
    fn materialize_links_creates_entry_and_manifest_entries() {
        let (root, profile, links) = fixture("create", &["dsh-tauri", "dsh-tauri-ui"]);

        materialize_links(&profile, &links).unwrap();

        for link in &links {
            assert!(
                internal_plugin_entry_is_ready(&link.entry),
                "{} entry must be readable",
                link.id
            );
        }
        let manifest = manifest(&profile);
        assert_eq!(manifest["dependencies"]["dsh-tauri"], links[0].spec);
        assert_eq!(manifest["dependencies"]["dsh-tauri-ui"], links[1].spec);
        // 用户既有依赖与 bundle 顺序必须原样保留，新 bundle 追加在末尾
        assert_eq!(
            manifest["dependencies"]["dshmarket"],
            "github:dsh-market/dshmarket"
        );
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "dshmarket",
                "dsh-tauri",
                "dsh-tauri-ui"
            ])
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_links_replaces_broken_entry_and_is_idempotent() {
        let (root, profile, links) = fixture("replace", &["dsh-tauri"]);
        let entry = links[0].entry.clone();
        std::fs::create_dir_all(&entry).unwrap();
        std::fs::write(entry.join("partial"), "broken").unwrap();

        materialize_links(&profile, &links).unwrap();
        materialize_links(&profile, &links).unwrap();

        assert!(internal_plugin_entry_is_ready(&entry));
        assert!(!entry.join("partial").exists());
        let manifest = manifest(&profile);
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["@deepseek-ai/dsh-base", "dshmarket", "dsh-tauri"])
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_links_creates_scoped_entry_parent() {
        // 预设可显式声明 scoped 包名（installed_name 以 package 为准，见
        // installed.rs::installed_name_resolves_package_else_id），入口落在
        // node_modules/@scope/ 下：兜底必须自己补齐父目录。
        let scope = "@baihejiangnan/dsh-session-context-menu";
        let (root, profile, links) = fixture("scoped", &[scope]);

        materialize_links(&profile, &links).unwrap();

        assert!(internal_plugin_entry_is_ready(&links[0].entry));
        let manifest = manifest(&profile);
        assert_eq!(manifest["dependencies"][scope], links[0].spec);
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "dshmarket",
                "@baihejiangnan/dsh-session-context-menu"
            ])
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_links_reports_unresolvable_source() {
        let (root, profile, links) = fixture("missing-source", &["dsh-tauri"]);
        std::fs::remove_dir_all(&links[0].bundled).unwrap();

        let error = materialize_links(&profile, &links).expect_err("missing source must fail");

        assert!(
            error.starts_with("INTERNAL_PLUGIN_OFFLINE_LINK_FAILED:"),
            "{error}"
        );
        assert!(error.contains("dsh-tauri"), "{error}");
        // 失败时不得写入清单：半成品清单会让下一次启动少一个 bundle
        let manifest = manifest(&profile);
        assert!(manifest["dependencies"].get("dsh-tauri").is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn upsert_manifest_rejects_non_object_manifest() {
        let links = vec![OfflineLink {
            id: "dsh-tauri".to_string(),
            name: "dsh-tauri".to_string(),
            spec: "link:C:/x".to_string(),
            bundled: PathBuf::from("C:/x"),
            entry: PathBuf::from("C:/p/node_modules/dsh-tauri"),
        }];
        let mut manifest = serde_json::json!([]);

        let error = upsert_manifest(&mut manifest, &links).expect_err("array manifest must fail");

        assert!(
            error.starts_with("INTERNAL_PLUGIN_OFFLINE_MANIFEST_INVALID:"),
            "{error}"
        );
    }

    #[test]
    fn materialize_links_holds_profile_writer_lock_and_releases_it() {
        let (root, profile, links) = fixture("writer-lock", &["dsh-tauri"]);
        let held = crate::service::plugin::process::acquire_plugin_writer_lock(&profile).unwrap();

        let error = materialize_links(&profile, &links)
            .expect_err("materialization must not read or write manifest without the writer lock");

        assert!(
            error.starts_with("INTERNAL_PLUGIN_OFFLINE_MANIFEST_LOCK_FAILED:"),
            "{error}"
        );
        assert!(!internal_plugin_entry_is_ready(&links[0].entry));
        drop(held);

        materialize_links(&profile, &links).unwrap();
        let _reacquired = crate::service::plugin::process::acquire_plugin_writer_lock(&profile)
            .expect("successful materialization must release the writer lock");
        drop(_reacquired);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn materialize_links_skips_package_replaced_by_another_source() {
        let (root, profile, links) = fixture("concurrent-source", &["dsh-tauri", "dsh-tauri-ui"]);
        let replaced_entry = links[0].entry.clone();
        std::fs::create_dir_all(&replaced_entry).unwrap();
        std::fs::write(
            replaced_entry.join("package.json"),
            r#"{"name":"dsh-tauri","version":"9.9.9"}"#,
        )
        .unwrap();
        std::fs::write(replaced_entry.join("marker"), "external install").unwrap();
        let manifest_path = profile.join("package.json");
        let mut manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        manifest["dependencies"]["dsh-tauri"] = serde_json::json!("9.9.9");
        manifest["dsh"]["profile"]["bundles"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!("dsh-tauri"));
        std::fs::write(&manifest_path, manifest.to_string()).unwrap();

        materialize_links(&profile, &links).unwrap();

        assert!(replaced_entry.join("marker").is_file());
        assert_eq!(
            std::fs::read_to_string(replaced_entry.join("package.json")).unwrap(),
            r#"{"name":"dsh-tauri","version":"9.9.9"}"#
        );
        assert!(internal_plugin_entry_is_ready(&links[1].entry));
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(after["dependencies"]["dsh-tauri"], "9.9.9");
        assert_eq!(
            after["dependencies"]["dsh-tauri-ui"],
            links[1].spec.as_str()
        );
        assert!(
            after["dsh"]["profile"]["bundles"]
                .as_array()
                .unwrap()
                .iter()
                .any(|bundle| bundle == "dsh-tauri-ui")
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
