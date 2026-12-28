//! 预打包核心的多版本管理：列出、切换、下载历史版本、卸载。
//!
//! 磁盘布局：激活版本固定为 `dependencies/dsh`（既有代码全部依赖该路径），
//! 历史版本存放在 `dependencies/<tag>` 槽位，切换/卸载依赖既有版本行。本地
//! 核心的探测见 [`super::local`]，来源判定与活动入口见 [`super::source`]。
//!
//! 随包资源构建（离线包）不适用上面的目录互换：随包内核必须留在安装目录里
//! （`$Resources/dsh`，见 [`config::dependencies::bundled_core_dir`]），它在面板里
//! 作为固定置顶的「本地」行存在，切换只是把 `dsh` 依赖根指向目标槽位或指回随包内核。

use crate::AppHandle;
use crate::config;
use crate::service::{download, fs_guard, workflow};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::is_directory_core;
use super::legacy::preserve_directory_core;
use super::local::{
    LocalCore, LocalCoreLayout, find_user_dsh_bin, local_core, local_core_for_layout,
};
use super::source::{
    CoreSource, HarnessCore, active_is_bundled, active_source, core_supports_bundled_plugins,
    ensure_app_core_supported,
};

/// 随包内核的行 id：面板据此置顶并标记「本地」，[`set_active`] 据此切回随包内核。
const BUNDLED_CORE_ID: &str = "app-bundled";

/// `dependencies` 目录（下载的核心槽位与普通安装的 `dsh` 激活目录的共同父级）。
///
/// 位置由依赖根决定（默认 AppData，用户可搬到别的盘，见 `config::dependencies::deps_root`）：
/// 槽位是桌面端自己下载的产物，即使清单把激活核心托管到安装包资源（离线包
/// `$Resources/dsh`）也不能让下载产物写进安装目录——那里在 macOS `.app` 上是签名的
/// 只读内容、在 Linux deb 里属于 root，且会随应用升级被覆盖。
fn dependencies_dir<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> PathBuf {
    config::dependencies::deps_root(app_handle)
}

fn same_dir(left: &Path, right: &Path) -> bool {
    match (dunce::canonicalize(left), dunce::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => dunce::simplified(left) == dunce::simplified(right),
    }
}

fn npm_dependencies_dir<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> PathBuf {
    config::dependencies::npm_deps_root(app_handle)
}

fn asar_active_dir<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> PathBuf {
    dependencies_dir(app_handle).join("dsh")
}

fn running_npm<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> bool {
    config::dependencies::active_root(app_handle, config::dependencies::DEP_DSH)
        .starts_with(npm_dependencies_dir(app_handle))
}

fn running_asar<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> bool {
    let active = dunce::simplified(&config::dependencies::active_root(
        app_handle,
        config::dependencies::DEP_DSH,
    ))
    .to_path_buf();
    active == dunce::simplified(&asar_active_dir(app_handle))
}

fn installed_asar_slot<R: tauri::Runtime>(dir: &Path, app: &AppHandle<R>) -> bool {
    config::core_archive_in(dir).is_some()
        && config::core_entry_exists(&config::dsh_binary_at(dir, app))
}

fn installed_npm_slot<R: tauri::Runtime>(dir: &Path, app: &AppHandle<R>) -> bool {
    config::core_archive_in(dir).is_none()
        && config::core_entry_exists(&config::dsh_binary_at(dir, app))
}

fn existing_slot_dir_in(root: &Path, slot: &str) -> Option<PathBuf> {
    let path = safe_slot_path(root, slot).ok()?;
    path.is_dir().then_some(path)
}

/// 定位已下载的 asar 槽位：`dependencies/<tag>` 存在时返回该目录。
fn existing_slot_dir<R: tauri::Runtime>(app_handle: &AppHandle<R>, slot: &str) -> Option<PathBuf> {
    existing_slot_dir_in(&dependencies_dir(app_handle), slot)
}

fn existing_npm_slot_dir<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    slot: &str,
) -> Option<PathBuf> {
    existing_slot_dir_in(&npm_dependencies_dir(app_handle), slot)
}

/// 构造槽位路径，并拒绝越出 dependencies 根目录的既有路径或符号链接。
fn safe_slot_path(deps: &Path, tag: &str) -> Result<PathBuf, String> {
    fs_guard::validate_id(tag)?;
    let path = deps.join(tag);
    if path.exists() {
        fs_guard::ensure_within(&path, deps)?;
    }
    Ok(path)
}

/// 读取发行版目录 `package.json` 中 `@deepseek-ai/dsh` 依赖版本（历史槽位展示用）。
fn read_manifest_dsh_version(dir: &Path) -> Option<String> {
    config::dsh_version_at(&config::manifest_in(dir))
}

/// 核心列表：本地核心 + deepseek-harness-pkg 各发布版本（按版本去重）。
///
/// 版本行数据源为 GitHub releases（`fetch_dsh_pkg_releases`，最新在前，含
/// Pre-release label）：预览版（label 或 tag 命名，见 `download::is_preview_tag`）
/// 照常列出供手动下载安装，仅带「预览版」标记、不参与更新提示。pkg 仓库会对
/// 同一版本打多个 tag（含测试打包），这里按版本去重——同一版本只保留**最后一个**
/// tag，预览标记以保留的 tag 为准。releases 拉取失败（离线/限流）时回退 git
/// tags（无 label，预览标记按 tag 命名兜底），再失败降级为磁盘扫描，只列出
/// 本地、激活与已下载的历史版本。
pub async fn list(app_handle: &AppHandle, core_asar: Option<bool>) -> Vec<HarnessCore> {
    let core_asar = core_asar.unwrap_or_else(|| config::get_store_dat_setting(app_handle).core_asar);
    if core_asar {
        let (release_metas, remote_catalog_available) = fetch_release_catalog(app_handle).await;
        rows_with_release_catalog(app_handle, release_metas, remote_catalog_available)
    } else {
        match download::npm::fetch_versions(app_handle).await {
            Ok(versions) => rows_with_npm_catalog(app_handle, versions, true),
            Err(error) => {
                log::warn!(
                    "Failed to fetch dsh versions from npm ({}), falling back to disk scan",
                    error
                );
                rows_with_npm_catalog(app_handle, Vec::new(), false)
            }
        }
    }
}

/// 版本行数据源：GitHub releases → git tags → 空（离线/限流时调用方降级为磁盘扫描）。
async fn fetch_release_catalog(app_handle: &AppHandle) -> (Vec<download::DshPkgReleaseMeta>, bool) {
    match download::fetch_dsh_pkg_releases(app_handle).await {
        Ok(metas) => (metas, true),
        Err(e) => {
            log::warn!(
                "Failed to fetch dsh pkg releases ({}), falling back to git tags",
                e
            );
            match download::fetch_dsh_pkg_tags(app_handle).await {
                Ok(tags) => (
                    tags.into_iter()
                        .map(|(tag, _)| download::DshPkgReleaseMeta {
                            tag,
                            prerelease: false,
                        })
                        .collect(),
                    true,
                ),
                Err(e) => {
                    log::warn!("Failed to fetch dsh pkg tags: {}", e);
                    (Vec::new(), false)
                }
            }
        }
    }
}

/// 只用本地信息（激活记录 + 磁盘槽位）构造核心列表，不联网。
///
/// 核心切换是纯本地操作，回包不该等一轮 GitHub 往返（`fetch_dsh_pkg_releases`
/// 数秒级，离线更久）；切换后的「新激活行」与离线列表都走这条路。
fn list_local<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> Vec<HarnessCore> {
    if config::get_store_dat_setting(app_handle).core_asar {
        rows_with_release_catalog(app_handle, Vec::new(), false)
    } else {
        rows_with_npm_catalog(app_handle, Vec::new(), false)
    }
}

/// 按给定版本行数据源构造核心列表（`release_metas` 为空即离线/本地视图）。
fn rows_with_release_catalog<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    release_metas: Vec<download::DshPkgReleaseMeta>,
    remote_catalog_available: bool,
) -> Vec<HarnessCore> {
    let source = active_source(app_handle);
    let local = local_core(app_handle);
    let local_bin = local
        .as_ref()
        .map(|c| c.bin.to_string_lossy().into_owned())
        .or_else(|| find_user_dsh_bin(app_handle).map(|b| b.to_string_lossy().into_owned()));

    let mut rows: Vec<HarnessCore> = vec![HarnessCore {
        package_manager: local.as_ref().map(|core| core.layout.as_str().to_string()),
        id: "local".to_string(),
        source: CoreSource::Local,
        version: local
            .as_ref()
            .map(|c| c.version.clone())
            .unwrap_or_default(),
        tag: String::new(),
        path: local_bin.clone().unwrap_or_default(),
        dir: local
            .as_ref()
            .map(|c| c.package_dir.to_string_lossy().into_owned())
            .unwrap_or_default(),
        present: local.is_some(),
        active: source == CoreSource::Local,
        removable: false,
        preview: false,
        orphaned: false,
        bundled: false,
        error: None,
    }];

    // 当前要求的核心形态：asar 归档与展开后的目录树是并列的两条正路，只有与设置不符的
    // 目录核心才按历史遗留处理（退役槽位与 asar 模式下残留的目录核心）。
    let core_asar = config::get_store_dat_setting(app_handle).core_asar;

    // 随包资源构建（离线包）：随包内核独立成一行并置顶（`app-bundled`），用户仍可下载
    // 其它版本（槽位在 AppData）并切换，也可以切回它。
    let bundled_dir = config::dependencies::bundled_core_dir(app_handle);
    let bundled_active = active_is_bundled(app_handle);
    if let Some(dir) = &bundled_dir {
        let version = read_manifest_dsh_version(dir).unwrap_or_default();
        let dir_str = dir.to_string_lossy().into_owned();
        rows.insert(
            0,
            HarnessCore {
                package_manager: None,
                id: BUNDLED_CORE_ID.to_string(),
                source: CoreSource::App,
                version,
                tag: String::new(),
                path: dir_str.clone(),
                dir: dir_str,
                present: config::core_entry_exists(&config::dsh_binary_at(dir, app_handle)),
                active: bundled_active && !(core_asar && is_directory_core(dir)),
                removable: false,
                preview: false,
                orphaned: core_asar && is_directory_core(dir),
                bundled: true,
                error: None,
            },
        );
    }

    // 激活的预打包信息：tag（可空，旧安装无记录）+ 原地的 ASAR 目录状态。
    // ASAR 核心固定保留在 `dependencies/dsh`，即使当前生效的是 npm 或本地核心也要
    // 如实列出它的版本行；是否「当前使用」由实际活动根单独判断。
    let active_tag = config::get_store_dat_setting(app_handle).dsh_pkg_tag;
    let active_dir = dependencies_dir(app_handle).join("dsh");
    let actual_active = config::dependencies::active_root(app_handle, config::dependencies::DEP_DSH);
    let active_running = source == CoreSource::App && same_dir(&actual_active, &active_dir);
    let active_present = config::core_entry_exists(&config::dsh_binary_at(&active_dir, app_handle));
    // 激活核心按「版本」而非 tag 匹配版本行：pkg 仓库会对同一版本重打包/打
    // 测试 tag，版本行去重后保留的 tag 未必等于本机安装时的记录 tag。按 tag
    // 精确匹配会让激活版本行误标「未下载」并在列表底部多出一条重复激活行。
    // 激活副本的引擎版本：发行包清单里 `dependencies["@deepseek-ai/dsh"]` 是打包时钉住的
    // 引擎版本（版本行的版本号就是它），顶层 `version` 还滞后一个发行版。旧记录没有版本
    // 号时从激活目录兜底读取。
    let manifest_version = active_present
        .then(|| read_manifest_dsh_version(&active_dir))
        .flatten()
        .or_else(|| config::get_dsh_version(app_handle));
    // 就地安装的激活副本（`dependencies/dsh` 那一份目录）的 release 身份只认 store 里的
    // tag 记录：引擎版本号只是"版本行的版本号"，凭它认领版本行会把这份目录标成另一个
    // tag 的已装行——切换找不到槽位（CORE_VERSION_NOT_DOWNLOADED）、卸载找不到目录
    // （CORE_VERSION_NOT_FOUND），并吞掉核心更新提示（issue #790）。
    // 随包内核激活时（`app-bundled` 行已经代表它）不再让版本行认领同一份目录。
    let active_legacy = core_asar && is_directory_core(&active_dir);
    let installed_release = (!bundled_active && !active_legacy && active_present)
        .then(|| trusted_release_version(active_tag.as_deref(), manifest_version.as_deref()))
        .flatten();

    // 版本行：GitHub releases（最新在前，含 Pre-release label）→ 按版本去重，
    // 同版本只保留最后一个 tag。releases 拉取失败（离线/限流）时回退 git tags，
    // 预览标记按 tag 命名兜底（见 `download::is_preview_tag`）。
    let mut version_tags: Vec<(String, String, bool)> = Vec::new(); // (version, tag, preview)，保持首次出现顺序
    for meta in &release_metas {
        let Some(version) = download::parse_version_from_tag(&meta.tag) else {
            continue;
        };
        // 预览标记：GitHub Pre-release label 优先，tag 命名兜底（漏标 label 的
        // 预览版也按命名识别）
        let preview = meta.prerelease || download::is_preview_tag(&meta.tag);
        if let Some(entry) = version_tags.iter_mut().find(|(v, _, _)| v == &version) {
            // 同版本重复（测试打包）：保留最后一个 tag，预览标记以保留的 tag 为准
            entry.1 = meta.tag.clone();
            entry.2 = preview;
        } else {
            version_tags.push((version, meta.tag.clone(), preview));
        }
    }

    // 按 SemVer 从新到旧排列；预发布版本也按主版本和预发布标识参与排序。
    // 例如 0.1.2-alpha.1 应排在 0.1.1-rc.2 之前。
    version_tags.sort_by(|(a, _, _), (b, _, _)| {
        match (semver::Version::parse(a), semver::Version::parse(b)) {
            (Ok(a), Ok(b)) => b.cmp(&a),
            _ => b.cmp(a),
        }
    });

    // 激活行就地标记：按版本匹配激活核心（不置顶，作为普通版本行标 active）
    let mut active_rendered = false;
    for (version, catalog_tag, preview) in &version_tags {
        // 已安装的预打包核心：即使本次以本地核心运行（source=Local）也要如实标为
        // "已安装"，避免本地核心出现后预打包被当作未下载/消失（issue #54）。
        let in_place = installed_release.as_deref() == Some(version.as_str());
        // 就地安装的副本没有槽位目录，它的 release 身份取 store 里的 tag 记录：同版本被
        // 重打包时版本行去重后保留的 tag 未必是本机安装时的那个，按它生成的 id 切换/
        // 卸载会找不到目录（issue #790）。
        let tag = if in_place {
            active_tag.as_deref().unwrap_or(catalog_tag.as_str())
        } else {
            catalog_tag.as_str()
        };
        let slot =
            existing_slot_dir(app_handle, tag).filter(|slot| installed_asar_slot(slot, app_handle));
        let slot_active = source == CoreSource::App
            && slot.as_ref().is_some_and(|slot| same_dir(&actual_active, slot));
        let is_active = (in_place && active_running) || slot_active;
        if is_active {
            active_rendered = true;
        }
        let removable = !in_place && !slot_active && slot.is_some();
        let (present, path, dir) = if in_place {
            let s = active_dir.to_string_lossy().into_owned();
            (active_present, s.clone(), s)
        } else if let Some(slot) = slot {
            let s = slot.to_string_lossy().into_owned();
            (true, s.clone(), s)
        } else {
            (false, String::new(), String::new())
        };
        rows.push(HarnessCore {
            package_manager: None,
            id: format!("app-{tag}"),
            source: CoreSource::App,
            version: version.clone(),
            tag: tag.to_string(),
            path,
            dir,
            present,
            active: is_active,
            removable,
            preview: *preview,
            orphaned: false,
            bundled: false,
            error: None,
        });
    }

    // 激活副本没能对上任何版本行（离线/限流/tag 被移除/记录与清单不一致）：补一行没有
    // release 身份的旧激活行，按清单引擎版本如实呈现为"已安装"，激活入口走
    // `set_active("app")`。它没有槽位目录，因此既不列 tag 也不提供卸载（issue #790）。
    // 纳入版本行之后，保持列表不置顶；无论当前是否以本地核心运行都要列出，
    // 避免"本地核心出现后预打包消失"。
    // 随包内核已独立成行时不再兜底：`active_dir` 就是随包目录，再补一行会把下载版本
    // 的旧 tag 指向随包目录，出现重复且错误的「当前使用中」。
    if !active_rendered && (active_running || active_legacy) && !bundled_active {
        rows.push(HarnessCore {
            package_manager: None,
            id: "app".to_string(),
            source: CoreSource::App,
            version: manifest_version.clone().unwrap_or_default(),
            tag: String::new(),
            path: active_dir.to_string_lossy().into_owned(),
            dir: active_dir.to_string_lossy().into_owned(),
            present: true,
            active: active_running && !active_legacy,
            removable: false,
            orphaned: active_legacy,
            bundled: false,
            // 无远程元数据（离线/限流）：预览标记按 tag 命名兜底
            preview: active_tag.as_deref().is_some_and(download::is_preview_tag),
            error: None,
        });
    }

    // 磁盘扫描：tags 拉取失败/限流，或存在已下载但不在 tags 列表的版本（被移除的
    // 测试打包）时，把已下载的 `dsh-*` 槽位补进列表；同样按版本去重。
    // 激活版本已由版本行（或底部激活行）呈现，先放入 seen 避免扫描再补一条重复行。
    // 只放可信的 release 身份：认不出身份时就别拿清单引擎版本顶替，否则版本号相同的
    // 真实槽位会被跳过，既看不见也卸不掉，更新提示还会当成「没装过」再让用户重下一遍
    // （issue #790）。
    let mut seen_versions: HashSet<String> =
        version_tags.iter().map(|(v, _, _)| v.clone()).collect();
    let known_tags: HashSet<String> = version_tags.iter().map(|(_, tag, _)| tag.clone()).collect();
    let mut seen_tags = known_tags.clone();
    if !bundled_active && let Some(v) = &installed_release {
        seen_versions.insert(v.clone());
    }
    if let Ok(entries) = std::fs::read_dir(dependencies_dir(app_handle)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // 槽位目录名即 tag（`dsh-0.1.0-rc.8-...`）。`dsh` 为激活目录，跳过。
            let tag = if name.starts_with("dsh-")
                || name.starts_with("src-")
                || name.starts_with(".retired-")
            {
                Some(name.clone())
            } else {
                None
            };
            let Some(tag) = tag else { continue };
            if !entry.path().is_dir() {
                continue;
            }
            let version = read_manifest_dsh_version(&entry.path())
                .or_else(|| download::parse_version_from_tag(&tag))
                .unwrap_or_default();
            let dir = entry.path();
            if safe_slot_path(&dependencies_dir(app_handle), &tag).is_err() {
                continue;
            }
            let legacy = is_directory_core(&dir) && (core_asar || name.starts_with(".retired-"));
            if !legacy && (version.is_empty() || !seen_tags.insert(tag.clone())) {
                continue;
            }
            let orphaned = legacy || (remote_catalog_available && !known_tags.contains(&tag));
            if !orphaned && !seen_versions.insert(version.clone()) {
                continue;
            }
            rows.push(HarnessCore {
                package_manager: None,
                id: if legacy {
                    format!("app-retired-{tag}")
                } else {
                    format!("app-{tag}")
                },
                source: CoreSource::App,
                version: version.clone(),
                tag: tag.clone(),
                path: dir.to_string_lossy().into_owned(),
                dir: dir.to_string_lossy().into_owned(),
                present: legacy || installed_asar_slot(&dir, app_handle),
                active: false,
                removable: true,
                // 无远程元数据（离线/限流）：预览标记按 tag 命名兜底
                preview: download::is_preview_tag(&tag),
                orphaned,
                bundled: false,
                error: legacy.then(|| {
                    "CORE_VERSION_LEGACY_DIRECTORY: managed directory cores are retired".to_string()
                }),
            });
        }
    }

    rows
}

/// 就地安装的激活副本（`dependencies/dsh`）的 release 身份：只认 store 里的 tag 记录，
/// 且记录里的版本号必须与清单里的引擎版本一致。
///
/// 发行包 package.json 里 `dependencies["@deepseek-ai/dsh"]` 是打包时钉住的引擎版本、
/// 顶层 `version` 还滞后一个发行版，都不是 release 身份；记录与清单不一致说明记录停在
/// 上一次安装（切换中断/就地覆盖），此时任何版本行都不能认领这份目录，交给无 tag 的
/// `app` 兜底行如实呈现（issue #790）。
fn trusted_release_version(
    active_tag: Option<&str>,
    manifest_version: Option<&str>,
) -> Option<String> {
    let version = active_tag.and_then(download::parse_version_from_tag)?;
    (Some(version.as_str()) == manifest_version).then_some(version)
}

fn rows_with_npm_catalog<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    versions: Vec<String>,
    remote_catalog_available: bool,
) -> Vec<HarnessCore> {
    let source = active_source(app_handle);
    let local = local_core(app_handle);
    let local_bin = local
        .as_ref()
        .map(|core| core.bin.to_string_lossy().into_owned())
        .or_else(|| find_user_dsh_bin(app_handle).map(|bin| bin.to_string_lossy().into_owned()));

    let mut rows: Vec<HarnessCore> = vec![HarnessCore {
        package_manager: local.as_ref().map(|core| core.layout.as_str().to_string()),
        id: "local".to_string(),
        source: CoreSource::Local,
        version: local
            .as_ref()
            .map(|core| core.version.clone())
            .unwrap_or_default(),
        tag: String::new(),
        path: local_bin.clone().unwrap_or_default(),
        dir: local
            .as_ref()
            .map(|core| core.package_dir.to_string_lossy().into_owned())
            .unwrap_or_default(),
        present: local.is_some(),
        active: source == CoreSource::Local,
        removable: false,
        preview: false,
        orphaned: false,
        bundled: false,
        error: None,
    }];

    let bundled_dir = config::dependencies::bundled_core_dir(app_handle);
    let bundled_active = active_is_bundled(app_handle);
    if let Some(dir) = &bundled_dir {
        let version = read_manifest_dsh_version(dir).unwrap_or_default();
        let dir_str = dir.to_string_lossy().into_owned();
        rows.insert(
            0,
            HarnessCore {
                package_manager: None,
                id: BUNDLED_CORE_ID.to_string(),
                source: CoreSource::App,
                version,
                tag: String::new(),
                path: dir_str.clone(),
                dir: dir_str,
                present: config::core_entry_exists(&config::dsh_binary_at(dir, app_handle)),
                active: bundled_active,
                removable: false,
                preview: false,
                orphaned: false,
                bundled: true,
                error: None,
            },
        );
    }

    let npm_root = npm_dependencies_dir(app_handle);
    let npm_running = source == CoreSource::App && running_npm(app_handle);
    let recorded = config::get_store_dat_setting(app_handle)
        .dsh_core_version
        .and_then(|value| config::normalize_core_version(&value));
    let active_slot = recorded.clone().and_then(|version| {
        existing_slot_dir_in(&npm_root, &version).filter(|dir| installed_npm_slot(dir, app_handle))
    });

    let mut active_rendered = false;
    for version in &versions {
        let slot = existing_slot_dir_in(&npm_root, version)
            .filter(|dir| installed_npm_slot(dir, app_handle));
        let is_active = npm_running && recorded.as_deref() == Some(version.as_str()) && slot.is_some();
        if is_active {
            active_rendered = true;
        }
        let removable = slot.is_some() && !is_active;
        let (present, path, dir) = if let Some(slot) = &slot {
            let slot = slot.to_string_lossy().into_owned();
            (true, slot.clone(), slot)
        } else {
            (false, String::new(), String::new())
        };
        rows.push(HarnessCore {
            package_manager: None,
            id: format!("app-{version}"),
            source: CoreSource::App,
            version: version.clone(),
            tag: String::new(),
            path,
            dir,
            present,
            active: is_active,
            removable,
            preview: download::npm::is_preview_version(version),
            orphaned: false,
            bundled: false,
            error: None,
        });
    }

    if npm_running && !active_rendered && let Some(dir) = &active_slot {
        rows.push(HarnessCore {
            package_manager: None,
            id: "app".to_string(),
            source: CoreSource::App,
            version: recorded.clone().unwrap_or_default(),
            tag: String::new(),
            path: dir.to_string_lossy().into_owned(),
            dir: dir.to_string_lossy().into_owned(),
            present: true,
            active: true,
            removable: false,
            orphaned: false,
            bundled: false,
            preview: recorded
                .as_deref()
                .is_some_and(download::npm::is_preview_version),
            error: None,
        });
    }

    if !npm_running && source == CoreSource::App && !bundled_active {
        let active_dir = config::get_dsh_install_path(app_handle);
        if config::core_entry_exists(&config::dsh_binary_at(&active_dir, app_handle)) {
            let tag = config::get_store_dat_setting(app_handle).dsh_pkg_tag.unwrap_or_default();
            let version = read_manifest_dsh_version(&active_dir).unwrap_or_else(|| {
                download::parse_version_from_tag(&tag).unwrap_or_default()
            });
            let dir = active_dir.to_string_lossy().into_owned();
            rows.push(HarnessCore {
                package_manager: None,
                id: "app".to_string(),
                source: CoreSource::App,
                version,
                tag,
                path: dir.clone(),
                dir,
                present: true,
                active: true,
                removable: false,
                preview: false,
                orphaned: false,
                bundled: false,
                error: None,
            });
        }
    }

    let mut seen_versions: HashSet<String> = versions.iter().cloned().collect();
    let mut seen_slots: HashSet<String> = versions.iter().cloned().collect();
    if let Some(version) = &recorded {
        seen_versions.insert(version.clone());
    }
    if let Ok(entries) = std::fs::read_dir(&npm_root) {
        for entry in entries.flatten() {
            let slot = entry.file_name().to_string_lossy().into_owned();
            if slot.starts_with('.') || slot.starts_with("dsh-") || slot.starts_with("src-") || !entry.path().is_dir() {
                continue;
            }
            if safe_slot_path(&npm_root, &slot).is_err() || !seen_slots.insert(slot.clone()) {
                continue;
            }
            let dir = entry.path();
            let version = read_manifest_dsh_version(&dir).unwrap_or_default();
            if version.is_empty() {
                continue;
            }
            let present = installed_npm_slot(&dir, app_handle);
            let orphaned = remote_catalog_available && !seen_versions.contains(&version);
            if !orphaned && !seen_versions.insert(version.clone()) {
                continue;
            }
            let dir_str = dir.to_string_lossy().into_owned();
            rows.push(HarnessCore {
                package_manager: None,
                id: format!("app-{slot}"),
                source: CoreSource::App,
                version: version.clone(),
                tag: String::new(),
                path: dir_str.clone(),
                dir: dir_str,
                present,
                active: false,
                removable: true,
                preview: download::npm::is_preview_version(&version),
                orphaned,
                bundled: false,
                error: None,
            });
        }
    }

    rows
}

/// 停止并清扫旧核心进程，确保核心来源变更时不会继续使用旧入口。
async fn stop_harness_for_core_switch(app_handle: &AppHandle) -> Result<(), String> {
    workflow::instances::require_exclusive_profile()?;
    if workflow::has_owned_process() {
        workflow::stop(app_handle.clone()).await?;
    }
    let handle = app_handle.clone();
    let profile = crate::service::profile::active_profile(app_handle);
    tauri::async_runtime::spawn_blocking(move || {
        workflow::instances::scope_sync(profile, || {
            workflow::terminate_stale_harness_processes(&handle)
        })
    })
    .await
    .map_err(|e| format!("CORE_SWITCH_STOP_FAILED: {e}"))??;
    Ok(())
}

/// 切换活动核心（持久化 + 预打包版本目录互换；服务重启由前端负责）。
///
/// `id` 取值：`local` | `app`（无 tag 记录的旧激活行）| `app-bundled`（随包内核）| `app-<tag>`。
pub async fn set_active(app_handle: &AppHandle, id: &str) -> Result<HarnessCore, String> {
    let transition_guard = if id == "app" || id == BUNDLED_CORE_ID || id == "local" {
        Some(workflow::acquire_core_transition().await?)
    } else {
        None
    };
    if id == "local" {
        let Some(core) = local_core(app_handle) else {
            return Err("CORE_LOCAL_NOT_FOUND: no local core detected".to_string());
        };
        // 低于最低支持版本的本地核心无法加载随包插件（issue #596）：显式切换同样
        // 拒绝并给出可操作提示，而不是让用户切过去再撞一次启动失败。
        let baseline = config::manifest::minimum_dsh_version(app_handle);
        if !core_supports_bundled_plugins(&core.version, baseline.as_deref()) {
            return Err(format!(
                "CORE_LOCAL_UNSUPPORTED: local dsh {} is outside the supported 0.3 series; install a supported version with npm or select an asar core in Settings > Core",
                core.version,
            ));
        }
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::Local.as_str().to_string());
        });
        // 映射表记录「该依赖由系统环境满足」（`null`），与清单的 `Path | null` 语义一致。
        config::dependencies::record(app_handle, config::dependencies::DEP_DSH, None);
    } else if id == BUNDLED_CORE_ID {
        // 切回随包内核：它始终在安装目录里，只需把 dsh 依赖根指回去。
        let Some(bundled) = config::dependencies::bundled_core_dir(app_handle) else {
            return Err("CORE_BUNDLED_NOT_FOUND: this install ships no bundled core".to_string());
        };
        if !config::core_entry_exists(&config::dsh_binary_at(&bundled, app_handle)) {
            return Err("CORE_BUNDLED_NOT_FOUND: bundled core files are missing".to_string());
        }
        ensure_app_core_supported(
            &bundled,
            None,
            config::manifest::minimum_dsh_version(app_handle).as_deref(),
        )?;
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
            setting.dsh_pkg_tag = None;
            setting.dsh_pkg_commit = None;
            setting.dsh_core_version = None;
        });
        config::dependencies::record(app_handle, config::dependencies::DEP_DSH, Some(bundled));
    } else if id == "app" {
        ensure_app_core_supported(
            &config::get_dsh_install_path(app_handle),
            None,
            config::manifest::minimum_dsh_version(app_handle).as_deref(),
        )?;
        if !config::core_entry_exists(&config::get_dsh_binary_path(app_handle)) {
            return Err("CORE_APP_NOT_FOUND: bundled core is not installed".to_string());
        }
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
        });
        config::dependencies::record(
            app_handle,
            config::dependencies::DEP_DSH,
            Some(config::get_dsh_install_path(app_handle)),
        );
    } else if id.starts_with("app-retired-") {
        return Err(
            "CORE_VERSION_LEGACY_DIRECTORY: retired directory cores cannot be activated"
                .to_string(),
        );
    } else if let Some(tag) = id.strip_prefix("app-") {
        switch_app_version(app_handle, tag).await?;
    } else {
        return Err(format!("CORE_INVALID_ID: {id}"));
    }
    if let Err(error) = crate::service::cli::sync_from_settings(app_handle) {
        log::warn!("CLI shim sync after core switch failed: {error}");
    }
    // 先释放切换锁再构造回包：重启流程要拿同一把锁与启动串行化，而回包已是纯本地
    // 构造（`list_local`），不必也不该在锁内多做一步。
    drop(transition_guard);

    // 回包只用本地列表构造，不再调用联网的 `list()`：核心切换是本地操作，为拿一个
    // 返回行等一轮 GitHub 往返会让「切换核心」白等数秒（离线更久）。
    list_local(app_handle)
        .into_iter()
        .find(|c| c.active)
        .ok_or_else(|| "CORE_NOT_FOUND: active core disappeared after switch".to_string())
}

/// 改用本地 pnpm 核心：停止当前引擎，把包管理器偏好与活动核心一次性切到本地 pnpm 安装，
/// 并同步 CLI shim；不重建或改动任何托管核心目录（issue #1834）。
pub async fn switch_to_local_pnpm_core(
    app_handle: &AppHandle,
    expected_version: Option<&str>,
    expected_dir: Option<&str>,
) -> Result<HarnessCore, String> {
    let transition_guard = workflow::acquire_core_transition().await?;
    workflow::instances::require_exclusive_profile()?;
    let core = resolve_local_pnpm_core(app_handle, expected_version, expected_dir)?;
    let was_running = workflow::has_owned_process();
    if let Err(error) = stop_harness_for_core_switch(app_handle).await {
        drop(transition_guard);
        let mut message = error;
        if was_running && !workflow::has_owned_process() {
            match workflow::start(app_handle.clone()).await {
                Ok(()) => message.push_str("; previous core was restarted"),
                Err(restart) => {
                    message.push_str(&format!(
                        "; restarting the previous core failed: {restart}"
                    ))
                }
            }
        }
        return Err(message);
    }
    let old_setting = config::get_store_dat_setting(app_handle);
    let mut attempted = old_setting.clone();
    attempted.active_core = Some(CoreSource::Local.as_str().to_string());
    attempted.package_manager = config::PACKAGE_MANAGER_PNPM.to_string();
    let (row, value) = match apply_local_pnpm_switch(app_handle, &core) {
        Ok(applied) => applied,
        Err(failure) => {
            drop(transition_guard);
            let mut message = failure.message;
            if failure.rollback_ok && was_running && !workflow::has_owned_process() {
                match workflow::start(app_handle.clone()).await {
                    Ok(()) => message.push_str("; previous core was restarted"),
                    Err(restart) => {
                        message.push_str(&format!(
                            "; restarting the previous core failed: {restart}"
                        ))
                    }
                }
            } else if !failure.rollback_ok {
                message.push_str("; rollback failed, previous core was not restarted");
            }
            return Err(message);
        }
    };
    if let Err(error) = crate::service::cli::sync_from_settings(app_handle) {
        let rollback = rollback_local_pnpm_switch(app_handle, &old_setting, &attempted);
        let reverse_sync = crate::service::cli::sync_from_settings(app_handle).err();
        drop(transition_guard);
        let mut message = format!("CORE_SWITCH_SHIM_SYNC_FAILED: {error}");
        match rollback {
            Ok(()) => {
                if let Some(reverse_error) = reverse_sync {
                    message.push_str(&format!(
                        "; restoring previous CLI shims also failed: {reverse_error}"
                    ));
                }
                if was_running && !workflow::has_owned_process() {
                    match workflow::start(app_handle.clone()).await {
                        Ok(()) => message.push_str("; previous core was restarted"),
                        Err(restart) => {
                            message.push_str(&format!(
                                "; restarting the previous core failed: {restart}"
                            ))
                        }
                    }
                }
            }
            Err(rollback_error) => {
                message.push_str(&format!("; rollback failed: {rollback_error}"));
            }
        }
        return Err(message);
    }
    config::emit_staged_setting(app_handle, &value);
    drop(transition_guard);
    Ok(row)
}

fn resolve_local_pnpm_core<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    expected_version: Option<&str>,
    expected_dir: Option<&str>,
) -> Result<LocalCore, String> {
    let Some(core) = local_core_for_layout(app_handle, LocalCoreLayout::Pnpm) else {
        return Err("CORE_LOCAL_PNPM_NOT_FOUND: no pnpm-installed local core detected".to_string());
    };
    let baseline = config::manifest::minimum_dsh_version(app_handle);
    if !core_supports_bundled_plugins(&core.version, baseline.as_deref()) {
        return Err(format!(
            "CORE_LOCAL_UNSUPPORTED: local dsh {} is outside the supported 0.3 series; install a supported version with pnpm or select an asar core in Settings > Core",
            core.version,
        ));
    }
    if let Some(version) = expected_version
        && version != core.version
    {
        return Err(format!(
            "CORE_SWITCH_CHANGED: expected local pnpm core {version}, found {}",
            core.version
        ));
    }
    if let Some(dir) = expected_dir
        && !same_dir(Path::new(dir), &core.package_dir)
    {
        return Err(
            "CORE_SWITCH_CHANGED: local pnpm core path changed; refresh the core list and retry"
                .to_string(),
        );
    }
    Ok(core)
}

fn apply_local_pnpm_switch<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    expected: &LocalCore,
) -> Result<(HarnessCore, serde_json::Value), LocalPnpmSwitchFailure> {
    let old_setting = config::get_store_dat_setting(app_handle);
    let mut attempted = old_setting.clone();
    attempted.active_core = Some(CoreSource::Local.as_str().to_string());
    attempted.package_manager = config::PACKAGE_MANAGER_PNPM.to_string();
    let (_, value) = match config::stage_changed_setting_fields(app_handle, &old_setting, &attempted) {
        Ok(staged) => staged,
        Err(error) => {
            let rollback_ok = match config::rollback_changed_setting_fields(
                app_handle,
                &old_setting,
                &attempted,
            ) {
                Ok(_) => true,
                Err(rollback_error) => {
                    log::warn!(
                        "restoring setting after local pnpm switch save failure failed: {rollback_error}"
                    );
                    false
                }
            };
            return Err(LocalPnpmSwitchFailure {
                message: error,
                rollback_ok,
            });
        }
    };
    let current = local_core_for_layout(app_handle, LocalCoreLayout::Pnpm);
    let same_core = current.as_ref().is_some_and(|core| {
        same_dir(&core.package_dir, &expected.package_dir) && core.version == expected.version
    });
    if !same_core {
        return Err(local_pnpm_switch_failure(
            app_handle,
            &old_setting,
            &attempted,
            "CORE_SWITCH_CHANGED: the local pnpm core changed during the switch; please retry",
        ));
    }
    let row = list_local(app_handle)
        .into_iter()
        .find(|c| {
            c.active
                && c.source == CoreSource::Local
                && c.version == expected.version
                && same_dir(Path::new(&c.dir), &expected.package_dir)
        });
    match row {
        Some(row) => Ok((row, value)),
        None => {
            Err(local_pnpm_switch_failure(
                app_handle,
                &old_setting,
                &attempted,
                "CORE_SWITCH_CHANGED: active local core does not match the verified core",
            ))
        }
    }
}

#[derive(Debug)]
struct LocalPnpmSwitchFailure {
    message: String,
    rollback_ok: bool,
}

fn local_pnpm_switch_failure<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    old_setting: &config::Setting,
    attempted: &config::Setting,
    message: &str,
) -> LocalPnpmSwitchFailure {
    match rollback_local_pnpm_switch(app_handle, old_setting, attempted) {
        Ok(()) => LocalPnpmSwitchFailure {
            message: message.to_string(),
            rollback_ok: true,
        },
        Err(rollback_error) => LocalPnpmSwitchFailure {
            message: format!("{message}; rollback failed: {rollback_error}"),
            rollback_ok: false,
        },
    }
}

fn rollback_local_pnpm_switch<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    old_setting: &config::Setting,
    attempted: &config::Setting,
) -> Result<(), String> {
    config::rollback_changed_setting_fields(app_handle, old_setting, attempted).map(|_| ())
}

async fn rename_active_with_resweep(
    app_handle: &AppHandle,
    active_dir: &Path,
    backup_dir: &Path,
) -> Result<(), std::io::Error> {
    const SWEEP_ROUNDS: u32 = 2;
    for round in 1..=SWEEP_ROUNDS {
        let Err(e) = std::fs::rename(active_dir, backup_dir) else {
            return Ok(());
        };
        log::warn!("core dir locked (round {round}/{SWEEP_ROUNDS}), sweeping again: {e}");
        let handle = app_handle.clone();
        let profile = crate::service::profile::active_profile(app_handle);
        tauri::async_runtime::spawn_blocking(move || {
            workflow::instances::scope_sync(profile, || {
                workflow::terminate_stale_harness_processes(&handle)
            })
        })
        .await
        .map_err(std::io::Error::other)?
        .map_err(std::io::Error::other)?;
    }
    download::rename_with_retry(active_dir, backup_dir).await
}

fn active_asar_in_place<R: tauri::Runtime>(app_handle: &AppHandle<R>, slot: &str) -> bool {
    let active_dir = dependencies_dir(app_handle).join("dsh");
    config::get_store_dat_setting(app_handle).dsh_pkg_tag.as_deref() == Some(slot)
        && config::core_entry_exists(&config::dsh_binary_at(&active_dir, app_handle))
        && trusted_release_version(Some(slot), read_manifest_dsh_version(&active_dir).as_deref())
            .is_some()
}

async fn switch_app_version(app_handle: &AppHandle, slot: &str) -> Result<(), String> {
    let _transition_guard = workflow::acquire_core_transition().await?;
    workflow::instances::require_exclusive_profile()?;
    fs_guard::validate_id(slot)?;

    let active_asar_dir = dependencies_dir(app_handle).join("dsh");
    if active_asar_in_place(app_handle, slot) {
        return switch_asar_version(app_handle, slot, &active_asar_dir).await;
    }

    if let Some(target_dir) = existing_slot_dir(app_handle, slot) {
        if !installed_asar_slot(&target_dir, app_handle) {
            return Err(format!("CORE_VERSION_NOT_DOWNLOADED: {slot}"));
        }
        return switch_asar_version(app_handle, slot, &target_dir).await;
    }
    let Some(target_dir) = existing_npm_slot_dir(app_handle, slot) else {
        return Err(format!("CORE_VERSION_NOT_DOWNLOADED: {slot}"));
    };
    if !installed_npm_slot(&target_dir, app_handle) {
        return Err(format!("CORE_VERSION_NOT_DOWNLOADED: {slot}"));
    }
    let target_version = read_manifest_dsh_version(&target_dir).unwrap_or_else(|| slot.to_string());
    ensure_app_core_supported(
        &target_dir,
        Some(target_version.as_str()),
        config::manifest::minimum_dsh_version(app_handle).as_deref(),
    )?;
    let actual_active = config::dependencies::active_root(app_handle, config::dependencies::DEP_DSH);
    let already_running = active_source(app_handle) == CoreSource::App
        && running_npm(app_handle)
        && same_dir(&actual_active, &target_dir);
    if already_running {
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
        });
        return Ok(());
    }
    stop_harness_for_core_switch(app_handle).await?;
    config::dependencies::try_record(
        app_handle,
        config::dependencies::DEP_DSH,
        Some(target_dir),
    )
    .map_err(|error| format!("CORE_SWITCH_FAILED: {error}"))?;
    config::update_store_dat_setting(app_handle, |setting| {
        setting.active_core = Some(CoreSource::App.as_str().to_string());
        setting.dsh_core_version = Some(target_version);
    });
    Ok(())
}

async fn switch_asar_version(
    app_handle: &AppHandle,
    slot: &str,
    target_dir: &Path,
) -> Result<(), String> {
    let deps = dependencies_dir(app_handle);
    let active_dir = deps.join("dsh");
    let target_version = read_manifest_dsh_version(target_dir).unwrap_or_else(|| slot.to_string());
    ensure_app_core_supported(
        target_dir,
        Some(target_version.as_str()),
        config::manifest::minimum_dsh_version(app_handle).as_deref(),
    )?;

    let running_this_slot = running_asar(app_handle)
        && config::get_dsh_pkg_tag(app_handle).as_deref() == Some(slot)
        && config::core_entry_exists(&config::dsh_binary_at(&active_dir, app_handle));
    if running_this_slot {
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
        });
        return Ok(());
    }

    if config::dependencies::bundled_core_dir(app_handle).is_some() {
        stop_harness_for_core_switch(app_handle).await?;
        let commit = resolve_tag_commit(app_handle, slot, true).await;
        record_switch_identity(app_handle, slot, &target_version, true, commit);
        config::dependencies::record(app_handle, config::dependencies::DEP_DSH, Some(target_dir.to_path_buf()));
        return Ok(());
    }

    let active_matches_slot = config::get_dsh_pkg_tag(app_handle).as_deref() == Some(slot)
        && config::core_entry_exists(&config::dsh_binary_at(&active_dir, app_handle));
    if active_matches_slot {
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
        });
        config::dependencies::record(app_handle, config::dependencies::DEP_DSH, Some(active_dir));
        return Ok(());
    }

    // 切换前停止运行中的服务，避免目录被进程句柄锁定
    if workflow::has_owned_process() {
        workflow::stop(app_handle.clone()).await.map_err(|e| {
            format!(
                "CORE_SWITCH_STOP_FAILED: failed to stop harness before core switch at {}: {e}",
                active_dir.display()
            )
        })?;
    }
    {
        let handle = app_handle.clone();
        let profile = crate::service::profile::active_profile(app_handle);
        tauri::async_runtime::spawn_blocking(move || {
            workflow::instances::scope_sync(profile, || {
                workflow::terminate_stale_harness_processes(&handle)
            })
        })
        .await
        .map_err(|e| format!("CORE_SWITCH_STOP_FAILED: {e}"))??;
    }

    let backup_slot = asar_backup_slot(app_handle, &active_dir);
    let backup_dir = safe_slot_path(&deps, &backup_slot)?;
    let holding = deps.join(format!(".backup-holding-{}", std::process::id()));
    let stale_backup = deps.join(format!(".backup-stale-{}", std::process::id()));

    if backup_dir.exists() {
        download::rename_with_retry(&backup_dir, &holding)
            .await
            .map_err(|e| {
                format!(
                    "CORE_SWITCH_FAILED: {} -> {}: {e}",
                    backup_dir.display(),
                    holding.display()
                )
            })?;
    }
    if active_dir.exists()
        && let Err(e) = rename_active_with_resweep(app_handle, &active_dir, &backup_dir).await
    {
        if holding.exists() {
            let _ = download::rename_with_retry(&holding, &backup_dir).await;
        }
        let holders = workflow::core_dir_holders(&active_dir);
        log::error!("CORE_SWITCH_HOLDERS: {holders:?}");
        let holders = if holders.is_empty() {
            "no holders detected (diagnostic may be incomplete)".to_string()
        } else {
            holders.join("; ")
        };
        return Err(format!(
            "CORE_SWITCH_FAILED: {} -> {}: {e} (holders: {holders})",
            active_dir.display(),
            backup_dir.display()
        ));
    }
    if let Err(e) = download::rename_with_retry(target_dir, &active_dir).await {
        let rollback1 = download::rename_with_retry(&backup_dir, &active_dir).await;
        let rollback2 = if holding.exists() {
            download::rename_with_retry(&holding, &backup_dir).await
        } else {
            Ok::<(), std::io::Error>(())
        };
        return Err(format!(
            "CORE_SWITCH_FAILED: {} -> {}: {e} (rollback active: {}, rollback backup: {})",
            target_dir.display(),
            active_dir.display(),
            rollback1.is_ok(),
            rollback2.is_ok()
        ));
    }
    if holding.exists() && !download::remove_dir_with_retry(&holding).await {
        log::warn!(
            "CORE_SWITCH_WARNING: failed to remove stale backup {} after successful switch",
            holding.display()
        );
        if let Err(e) = download::rename_with_retry(&holding, &stale_backup).await {
            log::warn!(
                "CORE_SWITCH_WARNING: failed to rename stale backup to {}: {e}",
                stale_backup.display()
            );
        }
    }

    let commit = resolve_tag_commit(app_handle, slot, true).await;
    record_switch_identity(app_handle, slot, &target_version, true, commit);
    config::dependencies::record(app_handle, config::dependencies::DEP_DSH, Some(active_dir));
    Ok(())
}

fn asar_backup_slot(app_handle: &AppHandle, active_dir: &Path) -> String {
    config::get_dsh_pkg_tag(app_handle).unwrap_or_else(|| {
        format!(
            "dsh-{}",
            read_manifest_dsh_version(active_dir).unwrap_or_else(|| "unknown".to_string())
        )
    })
}

async fn resolve_tag_commit(app_handle: &AppHandle, tag: &str, asar: bool) -> Option<String> {
    if !asar {
        return None;
    }
    match download::fetch_dsh_pkg_tags(app_handle).await {
        Ok(tags) => tags.into_iter().find(|(t, _)| t == tag).map(|(_, c)| c),
        Err(e) => {
            log::warn!("failed to resolve commit for tag {tag}: {e}");
            None
        }
    }
}

fn record_switch_identity(
    app_handle: &AppHandle,
    slot: &str,
    version: &str,
    asar: bool,
    commit: Option<String>,
) {
    config::update_store_dat_setting(app_handle, |setting| {
        setting.active_core = Some(CoreSource::App.as_str().to_string());
        if asar {
            setting.dsh_pkg_tag = Some(slot.to_string());
            if let Some(commit) = commit {
                setting.dsh_pkg_commit = Some(commit);
            }
        } else {
            setting.dsh_core_version = Some(version.to_string());
        }
    });
}

fn record_managed_core(app_handle: &AppHandle) {
    config::dependencies::record(
        app_handle,
        config::dependencies::DEP_DSH,
        Some(dependencies_dir(app_handle).join("dsh")),
    );
}

fn validate_format_switch<R: tauri::Runtime>(
    core: &Path,
    app_handle: &AppHandle<R>,
    tag: &str,
    asar: bool,
) -> Result<(), String> {
    if config::core_archive_in(core).is_some() != asar
        || !config::core_entry_exists(&config::dsh_binary_at(core, app_handle))
        || trusted_release_version(Some(tag), read_manifest_dsh_version(core).as_deref()).is_none()
    {
        return Err(format!(
            "CORE_ASAR_SWITCH_FAILED: the downloaded core does not match {tag} and the requested format"
        ));
    }
    ensure_app_core_supported(
        core,
        Some(tag),
        config::manifest::minimum_dsh_version(app_handle).as_deref(),
    )
}

/// 执行基线的 ASAR 开关切换：目标为 ASAR 时走原来的 pkg 归档下载与目录替换；
/// 目标为 npm 通道时用 pnpm 安装对应版本到 `dependencies.npm/<version>` 并切活动根。
pub(crate) async fn switch_format_to(
    app_handle: &AppHandle,
    asar: bool,
    requested_tag: Option<&str>,
) -> Result<(), String> {
    let transition = workflow::acquire_core_transition().await?;
    workflow::instances::require_exclusive_profile()?;
    let setting = config::get_store_dat_setting(app_handle);
    if config::dependencies::bundled_core_dir(app_handle).is_some()
        || active_source(app_handle) != CoreSource::App
    {
        return Err("CORE_ASAR_SWITCH_UNSUPPORTED: select an installed managed release to switch its format".into());
    }
    if asar == setting.core_asar {
        return Ok(());
    }
    if asar {
        let Some(tag) = requested_tag else {
            return Err("CORE_ASAR_SWITCH_UNSUPPORTED: select an ASAR core version to switch to".into());
        };
        fs_guard::validate_id(tag)?;
        if download::parse_version_from_tag(tag).is_none() {
            return Err(format!(
                "CORE_ASAR_SWITCH_UNSUPPORTED: invalid core release tag {tag}"
            ));
        }
        let deps = dependencies_dir(app_handle);
        let staging = tempfile::Builder::new()
            .prefix(".core-format-")
            .tempdir_in(&deps)
            .map_err(|error| format!("CORE_ASAR_SWITCH_FAILED: {error}"))?;
        let staged_core = staging.path().join("core");
        download_core_into(app_handle, tag, &staged_core).await?;
        validate_format_switch(&staged_core, app_handle, tag, true)?;
        let target = deps.join("dsh");
        let backup = target.with_file_name(".dsh.backup");
        let old_entry = config::dsh_binary_at(&target, app_handle);
        let was_running = workflow::has_owned_process();
        let result = async {
            stop_harness_for_core_switch(app_handle).await?;
            download::commit_staged_install(&staged_core, &target, &backup).await
        }
        .await;
        if let Err(error) = result {
            drop(transition);
            if was_running
                && !workflow::has_owned_process()
                && config::core_entry_exists(&old_entry)
                && let Err(restart) = workflow::start(app_handle.clone()).await
            {
                return Err(format!(
                    "CORE_ASAR_SWITCH_FAILED: {error}; restarting the previous core failed: {restart}"
                ));
            }
            return Err(format!("CORE_ASAR_SWITCH_FAILED: {error}"));
        }
        let commit = if setting.dsh_pkg_tag.as_deref() == Some(tag) {
            setting.dsh_pkg_commit.clone()
        } else {
            resolve_tag_commit(app_handle, tag, true).await
        };
        config::update_store_dat_setting(app_handle, |setting| {
            setting.core_asar = true;
            setting.active_core = Some(CoreSource::App.as_str().to_string());
            setting.dsh_pkg_tag = Some(tag.to_string());
            setting.dsh_pkg_commit = commit;
        });
        record_managed_core(app_handle);
        if let Err(error) = crate::service::cli::sync_from_settings(app_handle) {
            log::warn!("CLI shim sync after core format switch failed: {error}");
        }
        return Ok(());
    }

    let version = if let Some(tag) = requested_tag {
        download::parse_version_from_tag(tag)
            .filter(|version| fs_guard::validate_id(version).is_ok())
    } else {
        read_manifest_dsh_version(&dependencies_dir(app_handle).join("dsh"))
            .or_else(|| config::get_dsh_version(app_handle))
            .filter(|version| fs_guard::validate_id(version).is_ok())
    }
    .ok_or_else(|| {
        "CORE_ASAR_SWITCH_UNSUPPORTED: select a core release to switch to the npm channel"
            .to_string()
    })?;
    let root = config::dependencies::npm_deps_root(app_handle);
    let dest = safe_slot_path(&root, &version)?;
    if !installed_npm_slot(&dest, app_handle) {
        let window = crate::utils::operation_window(app_handle)
            .ok_or("WINDOW_NOT_FOUND: current profile window missing")?;
        let mut tracker = download::ProgressTracker::new(&window, 1);
        super::install_into(app_handle, &dest, &version, &mut tracker).await?;
    }
    ensure_app_core_supported(
        &dest,
        Some(&version),
        config::manifest::minimum_dsh_version(app_handle).as_deref(),
    )?;
    let old_entry = config::dsh_binary_at(&dependencies_dir(app_handle).join("dsh"), app_handle);
    let was_running = workflow::has_owned_process();
    let result = async {
        stop_harness_for_core_switch(app_handle).await?;
        config::dependencies::try_record(
            app_handle,
            config::dependencies::DEP_DSH,
            Some(dest),
        )
        .map_err(|error| format!("CORE_ASAR_SWITCH_FAILED: {error}"))
    }
    .await;
    if let Err(error) = result {
        drop(transition);
        if was_running
            && !workflow::has_owned_process()
            && config::core_entry_exists(&old_entry)
            && let Err(restart) = workflow::start(app_handle.clone()).await
        {
            return Err(format!(
                "{error}; restarting the previous core failed: {restart}"
            ));
        }
        return Err(error);
    }
    config::update_store_dat_setting(app_handle, |setting| {
        setting.core_asar = false;
        setting.active_core = Some(CoreSource::App.as_str().to_string());
        setting.dsh_core_version = Some(version);
    });
    if let Err(error) = crate::service::cli::sync_from_settings(app_handle) {
        log::warn!("CLI shim sync after core format switch failed: {error}");
    }
    Ok(())
}

pub async fn download_version(app_handle: &AppHandle, tag: &str) -> Result<HarnessCore, String> {
    if !config::get_store_dat_setting(app_handle).core_asar {
        return Err(
            "CORE_ASAR_DISABLED: pkg releases are not downloaded while ASAR is disabled"
                .to_string(),
        );
    }
    // 路径安全：tag 直接进入 `dependencies/<tag>` 槽位路径，需挡 `..`/分隔符
    fs_guard::validate_id(tag)?;
    let dest = safe_slot_path(&dependencies_dir(app_handle), tag)?;
    if installed_asar_slot(&dest, app_handle) {
        return Ok(row_for_tag(app_handle, tag, &dest));
    }

    download_core_into(app_handle, tag, &dest).await?;
    Ok(row_for_tag(app_handle, tag, &dest))
}

pub async fn install_version(app_handle: &AppHandle, version: &str) -> Result<HarnessCore, String> {
    fs_guard::validate_id(version)?;
    let root = npm_dependencies_dir(app_handle);
    let dest = safe_slot_path(&root, version)?;
    if installed_npm_slot(&dest, app_handle) {
        return Ok(row_for_npm_version(app_handle, version, &dest));
    }
    let window = crate::utils::operation_window(app_handle)
        .ok_or("WINDOW_NOT_FOUND: current profile window missing")?;
    let mut tracker = download::ProgressTracker::new(&window, 1);
    super::install_into(app_handle, &dest, version, &mut tracker).await?;
    log::info!("Installed dsh core {version} to {}", dest.display());
    Ok(row_for_npm_version(app_handle, version, &dest))
}

async fn download_core_into(
    app_handle: &AppHandle,
    tag: &str,
    dest: &Path,
) -> Result<(), String> {
    let info = download::fetch_dsh_pkg_asset(app_handle, tag, Some(true))
        .await
        .map_err(|error| format!("CORE_METADATA_FAILED: {error}"))?;
    let digest = info.digest.ok_or_else(|| {
        format!("CORE_INTEGRITY_UNAVAILABLE: trusted SHA-256 unavailable for {tag}, cannot download safely")
    })?;
    let window = crate::utils::operation_window(app_handle)
        .ok_or("WINDOW_NOT_FOUND: current profile window missing")?;
    let mut tracker = download::ProgressTracker::new(&window, 2);
    tracker.start_phase("download", &format!("Downloading core version {tag}"));
    let mut urls = vec![info.asset_url.clone()];
    urls.extend(config::mirror_download_urls(&info.asset_url));
    let buffer = download::download_file_from_sources(&tracker, urls)
        .await
        .map_err(|error| format!("CORE_DOWNLOAD_FAILED: {error}"))?;
    download::verify_sha256(&buffer, &digest)
        .map_err(|error| format!("CORE_INTEGRITY_FAILED: {error}"))?;
    tracker.end_phase();
    let name = info
        .asset_url
        .rsplit('/')
        .next()
        .unwrap_or(&info.asset_url)
        .to_string();
    tracker.start_phase("extract", &format!("Extracting core version {tag}"));
    if is_directory_core(dest) {
        preserve_directory_core(
            dest,
            &dependencies_dir(app_handle),
            &format!(".retired-{tag}"),
        )?;
    }
    download::ensure_extract(&tracker, name, buffer, dest.to_path_buf())
        .await
        .map_err(|error| format!("CORE_EXTRACT_FAILED: {error}"))?;
    tracker.end_phase();
    log::info!("Downloaded dsh core {tag} to {}", dest.display());
    Ok(())
}
pub async fn remove_version(app_handle: &AppHandle, id: &str) -> Result<(), String> {
    // 随包内核随安装包分发，是内网/离线环境唯一的兜底内核：删掉就只能重装应用才能恢复。
    if id == BUNDLED_CORE_ID {
        return Err(
            "CORE_BUNDLED_PROTECTED: the bundled core ships with the app and cannot be removed"
                .to_string(),
        );
    }
    let _transition_guard = workflow::acquire_core_transition().await?;
    let retired = id.strip_prefix("app-retired-");
    let Some(tag) = retired.or_else(|| id.strip_prefix("app-")) else {
        return Err(format!("CORE_INVALID_ID: {id}"));
    };
    // 路径安全：tag 需通过字符集白名单（tag 形如 `dsh-0.1.0-rc.8-<commit>`），
    // 拒绝 `..`、分隔符等，防止 `remove_core("app-..")` 把目标推出依赖根目录。
    fs_guard::validate_id(tag)?;
    let dir = match (
        existing_slot_dir(app_handle, tag),
        existing_npm_slot_dir(app_handle, tag),
    ) {
        (Some(dir), _) => dir,
        (None, Some(dir)) => dir,
        (None, None) => return Err(format!("CORE_VERSION_NOT_FOUND: {tag}")),
    };
    let active_root = config::dependencies::active_root(app_handle, config::dependencies::DEP_DSH);
    let active_here = active_source(app_handle) == CoreSource::App && same_dir(&active_root, &dir);
    if retired.is_none() && active_here {
        return Err(format!(
            "CORE_ACTIVE_VERSION: cannot remove in-use version {tag}"
        ));
    }

    if retired.is_some() && !is_directory_core(&dir) {
        return Err(format!("CORE_INVALID_ID: {id}"));
    }

    // 快速路径：目录未被任何进程持有，一次删掉，全程不碰运行中的服务。
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => {
            log::info!("Removed dsh core slot {tag} at {}", dir.display());
            return Ok(());
        }
        Err(e) => {
            log::warn!("dsh core slot {tag} is locked ({e}); stopping the service before retry");
        }
    }

    // 慢路径：目录仍被句柄锁定（可能是上一份激活副本的残留进程加载着它）。
    if workflow::has_owned_process()
        && let Err(e) = workflow::stop(app_handle.clone()).await
    {
        log::warn!("failed to stop harness before core removal: {e}");
    }
    if !download::remove_dir_with_retry(&dir).await {
        return Err(format!(
            "CORE_REMOVE_FAILED: cannot remove {}",
            dir.display()
        ));
    }
    log::info!("Removed dsh core slot {tag} after stopping the service");
    Ok(())
}

/// 构造某个已下载 tag 的核心行（下载完成/已存在时返回）。
fn row_for_tag(app_handle: &AppHandle, tag: &str, dir: &Path) -> HarnessCore {
    let active = config::get_dsh_pkg_tag(app_handle).as_deref() == Some(tag)
        && active_source(app_handle) == CoreSource::App
        && running_asar(app_handle);
    let dir_str = dir.to_string_lossy().into_owned();
    HarnessCore {
        package_manager: None,
        id: format!("app-{tag}"),
        source: CoreSource::App,
        version: download::parse_version_from_tag(tag).unwrap_or_default(),
        tag: tag.to_string(),
        path: dir_str.clone(),
        dir: dir_str,
        present: true,
        active,
        removable: true,
        preview: download::is_preview_tag(tag),
        orphaned: false,
        bundled: false,
        error: None,
    }
}

fn row_for_npm_version(app_handle: &AppHandle, version: &str, dir: &Path) -> HarnessCore {
    let active = config::get_dsh_core_version(app_handle).as_deref() == Some(version)
        && active_source(app_handle) == CoreSource::App
        && running_npm(app_handle);
    let dir_str = dir.to_string_lossy().into_owned();
    HarnessCore {
        package_manager: None,
        id: format!("app-{version}"),
        source: CoreSource::App,
        version: version.to_string(),
        tag: String::new(),
        path: dir_str.clone(),
        dir: dir_str,
        present: true,
        active,
        removable: true,
        preview: download::npm::is_preview_version(version),
        orphaned: false,
        bundled: false,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_core_version() -> String {
        config::manifest::minimum_dsh_version_bundled()
            .expect("manifest declares engines.dsh.minimum")
    }

    fn write_core_archive(root: &Path) {
        let package = format!(
            r#"{{"name":"@deepseek-ai/dsh","version":"{}"}}"#,
            test_core_version()
        )
        .into_bytes();
        let json = serde_json::to_vec(&serde_json::json!({"files": {
            "package.json": {"size": package.len(), "offset": "0"},
            "node_modules": {"files": {"@deepseek-ai": {"files": {"dsh": {"files": {
                "package.json": {"size": package.len(), "offset": "0"},
                "lib": {"files": {"bin.js": {"size": 1, "offset": package.len().to_string()}}}
            }}}}}}
        }}))
        .unwrap();
        let payload = 4 + json.len() + (4 - json.len() % 4) % 4;
        let header = payload + 4;
        let mut bytes = Vec::new();
        for word in [4u32, header as u32, payload as u32, json.len() as u32] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&json);
        bytes.resize(8 + header, 0);
        bytes.extend_from_slice(&package);
        bytes.push(b'1');
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join(config::dsh_core_asar_filename()), bytes).unwrap();
    }

    fn write_directory_core(root: &Path) {
        write_directory_core_with_version(root, &test_core_version());
    }

    fn write_directory_core_with_version(root: &Path, version: &str) {
        let package = root.join("node_modules/@deepseek-ai/dsh");
        std::fs::create_dir_all(package.join("lib")).unwrap();
        std::fs::write(package.join("lib/bin.js"), "legacy").unwrap();
        std::fs::write(
            package.join("package.json"),
            format!(r#"{{"name":"@deepseek-ai/dsh","version":"{version}"}}"#),
        )
        .unwrap();
        std::fs::write(
            root.join(config::DSH_MANIFEST_RELATIVE),
            format!(r#"{{"dependencies":{{"@deepseek-ai/dsh":"{version}"}}}}"#),
        )
        .unwrap();
    }

    #[test]
    fn retirement_and_catalog_keep_legacy_cores_separate_from_asar_releases() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        let bin = scratch.path().join("bin");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "service::core::version::tests::retirement_catalog_child",
                "--nocapture",
            ])
            .env("DSH_TEST_RETIREMENT_ROOT", scratch.path())
            .env("DSH_DOWNLOAD_CACHE_DIR", scratch.path().join("cache"))
            .env("DSH_E2E_HOME", &home)
            .env("TAURI_WEBDRIVER_PORT", "4445")
            .env(
                "DSH_CLI_PATH",
                bin.join(if cfg!(windows) { "dsh.cmd" } else { "dsh" }),
            )
            .env("PATH", &bin)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", home.join("AppData/Roaming"))
            .env("LOCALAPPDATA", home.join("AppData/Local"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn retirement_catalog_child() {
        let Some(root) = std::env::var_os("DSH_TEST_RETIREMENT_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().app.app_directories_override = Some(
            tauri::utils::config::AppDirectoriesOverride::Root(root.join("app-data")),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .unwrap();
        let app = app.handle();
        let deps = dependencies_dir(app);
        let default = deps.join("dsh");
        let core_version = test_core_version();
        let tag = format!("dsh-{core_version}-123");
        let tag = tag.as_str();
        write_directory_core(&default);
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("app".to_string());
            setting.dsh_pkg_tag = Some(tag.to_string());
            setting.dsh_pkg_commit = Some("old".to_string());
        });
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(default.clone()));
        super::super::legacy::retire_directory_core(app).unwrap();
        let setting = config::get_store_dat_setting(app);
        assert_eq!(
            (
                setting.active_core,
                setting.dsh_pkg_tag,
                setting.dsh_pkg_commit
            ),
            (None, None, None)
        );
        assert!(is_directory_core(&deps.join(&tag)));
        assert!(!is_directory_core(&default));
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            default
        );
        super::super::legacy::retire_directory_core(app).unwrap();
        assert!(!deps.join(format!(".retired-{tag}")).exists());

        let catalog = || {
            vec![
                download::DshPkgReleaseMeta {
                    tag: format!("dsh-{core_version}-999"),
                    prerelease: true,
                },
                download::DshPkgReleaseMeta {
                    tag: tag.to_string(),
                    prerelease: false,
                },
            ]
        };
        let rows = rows_with_release_catalog(app, catalog(), true);
        let remote = rows
            .iter()
            .find(|row| row.id == format!("app-{tag}"))
            .unwrap();
        assert!(!remote.present && !remote.orphaned && !remote.preview);
        assert_eq!(
            rows.iter()
                .filter(|row| !row.orphaned && row.version == core_version)
                .count(),
            1
        );
        let legacy = rows
            .iter()
            .find(|row| row.id == format!("app-retired-{tag}"))
            .unwrap();
        assert!(legacy.present && legacy.orphaned && legacy.removable && !legacy.active);
        assert!(
            legacy
                .error
                .as_deref()
                .is_some_and(|error| error.starts_with("CORE_VERSION_LEGACY_DIRECTORY:"))
        );
        let offline = rows_with_release_catalog(app, Vec::new(), false);
        assert!(
            offline
                .iter()
                .any(|row| row.orphaned && row.dir == deps.join(tag).to_string_lossy())
        );

        let mapped = deps.join("custom-slot");
        write_directory_core(&mapped);
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(mapped.clone()));
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("app".to_string())
        });
        super::super::legacy::retire_directory_core(app).unwrap();
        assert!(!mapped.exists());
        assert!(is_directory_core(&deps.join(format!("dsh-{core_version}"))));
        assert_eq!(config::get_store_dat_setting(app).active_core, None);

        let npm = root.join("bin");
        write_directory_core_with_version(&npm, &core_version);
        std::fs::write(
            npm.join(if cfg!(windows) { "dsh.cmd" } else { "dsh" }),
            "user shim",
        )
        .unwrap();
        let local_package = npm.join("node_modules/@deepseek-ai/dsh");
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("local".to_string())
        });
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(npm.clone()));
        super::super::legacy::retire_directory_core(app).unwrap();
        assert!(local_package.join("lib/bin.js").is_file());
        assert_eq!(
            config::get_store_dat_setting(app).active_core.as_deref(),
            Some("local")
        );
        assert_eq!(active_source(app), CoreSource::Local);
        let local_rows = rows_with_release_catalog(app, Vec::new(), false);
        assert!(
            local_rows
                .iter()
                .any(|row| row.id == "local" && row.present && row.active && !row.orphaned)
        );

        let resources = root.join("installed-resources/core");
        write_directory_core(&resources);
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("app".to_string())
        });
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(resources.clone()));
        super::super::legacy::retire_directory_core(app).unwrap();
        assert!(
            resources
                .join("node_modules/@deepseek-ai/dsh/lib/bin.js")
                .is_file()
        );
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            default
        );
        super::super::legacy::retire_directory_core(app).unwrap();

        preserve_directory_core(&deps.join(tag), &deps, &format!(".retired-{tag}")).unwrap();
        write_core_archive(&deps.join(tag));
        let rows = rows_with_release_catalog(app, catalog(), true);
        assert!(
            rows.iter()
                .any(|row| row.id == format!("app-{tag}") && row.present && !row.orphaned)
        );
        assert!(
            rows.iter()
                .any(|row| row.id == format!("app-retired-.retired-{tag}") && row.orphaned)
        );
        assert!(ensure_app_core_supported(
            &deps.join(tag),
            Some(tag),
            Some(core_version.as_str())
        )
        .is_ok());

        // 目录版核心是当前要求的格式：关闭 asar 后刚下载的目录核心必须原地保留，
        // 只有 asar 模式下才把它当历史残留退役。
        config::update_store_dat_setting(app, |setting| setting.core_asar = false);
        write_directory_core(&default);
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(default.clone()));
        super::super::legacy::retire_directory_core(app).unwrap();
        assert!(is_directory_core(&default));
        assert!(config::core_entry_exists(&config::dsh_binary_at(&default, app)));
        let directory_rows = rows_with_release_catalog(app, Vec::new(), false);
        let active_row = directory_rows
            .iter()
            .find(|row| row.active)
            .expect("directory core must stay active");
        assert!(!active_row.orphaned && active_row.present);
    }

    #[test]
    fn in_place_asar_slot_remains_activatable() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        let bin = scratch.path().join("bin");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "service::core::version::tests::in_place_asar_slot_child",
                "--nocapture",
            ])
            .env("DSH_TEST_INPLACE_ROOT", scratch.path())
            .env("DSH_DOWNLOAD_CACHE_DIR", scratch.path().join("cache"))
            .env("DSH_E2E_HOME", &home)
            .env("TAURI_WEBDRIVER_PORT", "4446")
            .env(
                "DSH_CLI_PATH",
                bin.join(if cfg!(windows) { "dsh.cmd" } else { "dsh" }),
            )
            .env("PATH", &bin)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", home.join("AppData/Roaming"))
            .env("LOCALAPPDATA", home.join("AppData/Local"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn in_place_asar_slot_child() {
        let Some(root) = std::env::var_os("DSH_TEST_INPLACE_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().app.app_directories_override = Some(
            tauri::utils::config::AppDirectoriesOverride::Root(root.join("app-data")),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .unwrap();
        let app = app.handle();
        let active = dependencies_dir(app).join("dsh");
        write_core_archive(&active);
        let tag = format!("dsh-{}-43048423223", test_core_version());
        config::update_store_dat_setting(app, |setting| {
            setting.dsh_pkg_tag = Some(tag.clone());
        });
        assert!(active_asar_in_place(app, &tag));
        assert!(!active_asar_in_place(
            app,
            &format!("dsh-{}-43048423224", test_core_version())
        ));
        assert!(existing_slot_dir(app, &tag).is_none());
        std::fs::remove_dir_all(&active).unwrap();
        assert!(!active_asar_in_place(app, &tag));
    }

    #[test]
    fn slot_paths_reject_traversal_and_accept_release_tag() {
        let root = std::env::temp_dir().join(format!("dsh-core-slots-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();

        assert!(safe_slot_path(&root, "foo/../../target").is_err());
        let valid = "dsh-0.1.0-rc.8-32331963388";
        let expected = root.join(valid);
        assert_eq!(safe_slot_path(&root, valid).unwrap(), expected);

        std::fs::create_dir_all(&expected).unwrap();
        assert_eq!(safe_slot_path(&root, valid).unwrap(), expected);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn slot_paths_reject_symlink_escape() {
        let root = std::env::temp_dir().join(format!("dsh-core-slots-link-{}", std::process::id()));
        let outside =
            std::env::temp_dir().join(format!("dsh-core-slots-outside-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("dsh-evil")).unwrap();

        assert!(safe_slot_path(&root, "dsh-evil").is_err());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[test]
    fn trusted_release_version_requires_record_manifest_agreement() {
        // 记录与清单引擎版本一致（正常安装/切换）：可信
        assert_eq!(
            trusted_release_version(Some("dsh-0.2.0-rc.2-36556493178"), Some("0.2.0-rc.2")),
            Some("0.2.0-rc.2".to_string())
        );
        // 记录停在上一份安装（就地覆盖安装/切换中断）：不可信，交给无 tag 的兜底行，
        // 否则会把激活目录认领成记录里那个 tag 的已装行（issue #790）
        assert_eq!(
            trusted_release_version(Some("dsh-0.1.7-rc.2-36024748146"), Some("0.2.0-rc.2")),
            None
        );
        // 无 tag 记录 / tag 解析不出 / 清单读不到版本：都不可信
        assert_eq!(trusted_release_version(None, Some("0.2.0-rc.2")), None);
        assert_eq!(
            trusted_release_version(Some("dsh-latest"), Some("0.2.0-rc.2")),
            None
        );
        assert_eq!(
            trusted_release_version(Some("dsh-0.2.0-rc.2-36556493178"), None),
            None
        );
    }
    #[test]
    fn npm_catalog_marks_the_recorded_npm_core_active() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "service::core::version::tests::npm_catalog_child",
                "--nocapture",
            ])
            .env("DSH_TEST_NPM_CATALOG_ROOT", scratch.path())
            .env("DSH_DOWNLOAD_CACHE_DIR", scratch.path().join("cache"))
            .env("DSH_E2E_HOME", &home)
            .env("TAURI_WEBDRIVER_PORT", "4445")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", home.join("appdata"))
            .env("LOCALAPPDATA", home.join("local"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn npm_catalog_child() {
        let Some(root) = std::env::var_os("DSH_TEST_NPM_CATALOG_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().app.app_directories_override = Some(
            tauri::utils::config::AppDirectoriesOverride::Root(root.join("app-data")),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .unwrap();
        let app = app.handle();
        let version = test_core_version();
        let npm_root = npm_dependencies_dir(app);
        let slot = npm_root.join(&version);
        write_directory_core_with_version(&slot, &version);
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(slot.clone()));
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("app".to_string());
            setting.dsh_core_version = Some(version.clone());
            setting.core_asar = false;
        });
        let rows = rows_with_npm_catalog(app, vec![version.clone()], true);
        let row = rows
            .iter()
            .find(|row| row.id == format!("app-{version}"))
            .expect("npm version row");
        assert!(row.active && row.present && !row.removable);
        assert_eq!(row.tag, "");
        assert!(rows.iter().all(|row| row.tag.is_empty()));
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            slot
        );
        let asar_rows = rows_with_release_catalog(app, Vec::new(), false);
        assert!(
            asar_rows
                .iter()
                .all(|row| row.id != format!("app-{version}"))
        );
        let asar_dir = dependencies_dir(app).join("dsh");
        write_core_archive(&asar_dir);
        let asar_tag = format!("dsh-{version}-43048423223");
        config::update_store_dat_setting(app, |setting| {
            setting.dsh_pkg_tag = Some(asar_tag.clone());
        });
        let asar_rows = rows_with_release_catalog(
            app,
            vec![download::DshPkgReleaseMeta {
                tag: asar_tag.clone(),
                prerelease: false,
            }],
            true,
        );
        let preserved = asar_rows
            .iter()
            .find(|row| row.id == format!("app-{asar_tag}"))
            .expect("preserved in-place asar row");
        assert!(preserved.present && !preserved.active && !preserved.removable);
        assert_eq!(preserved.dir, asar_dir.to_string_lossy());
    }

    #[test]
    fn switch_to_local_pnpm_core_uses_isolated_layout_and_keeps_managed_core() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        let bin = scratch.path().join("bin");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "service::core::version::tests::switch_to_local_pnpm_core_child",
                "--nocapture",
            ])
            .env("DSH_TEST_LOCAL_PNPM_ROOT", scratch.path())
            .env("DSH_DOWNLOAD_CACHE_DIR", scratch.path().join("cache"))
            .env("DSH_E2E_HOME", &home)
            .env("TAURI_WEBDRIVER_PORT", "4445")
            .env("PATH", &bin)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", home.join("appdata"))
            .env("LOCALAPPDATA", home.join("local"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("PNPM_HOME", scratch.path().join("pnpm-home"))
            .env_remove("NPM_CONFIG_PREFIX")
            .env_remove("npm_config_prefix")
            .env_remove("MISE_DATA_DIR");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn switch_to_local_pnpm_core_child() {
        let Some(root) = std::env::var_os("DSH_TEST_LOCAL_PNPM_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let version = test_core_version();
        let pnpm_home = std::env::var_os("PNPM_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("pnpm-home"));
        let local_pkg = pnpm_home
            .join("global/v11/366a1d-18f20063dec3b9c2-0/node_modules/@deepseek-ai/dsh");
        std::fs::create_dir_all(local_pkg.join("lib")).unwrap();
        std::fs::write(local_pkg.join("lib/bin.js"), "local pnpm entry").unwrap();
        std::fs::write(
            local_pkg.join("package.json"),
            format!(r#"{{"name":"@deepseek-ai/dsh","version":"{version}"}}"#),
        )
        .unwrap();
        let local_bin = pnpm_home.join("bin").join(if cfg!(windows) {
            "dsh.cmd"
        } else {
            "dsh"
        });
        std::fs::create_dir_all(local_bin.parent().unwrap()).unwrap();
        std::fs::write(&local_bin, "local dsh fixture").unwrap();

        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().app.app_directories_override = Some(
            tauri::utils::config::AppDirectoriesOverride::Root(root.join("app-data")),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .unwrap();
        let app = app.handle();

        let managed = dependencies_dir(app).join("dsh");
        write_directory_core(&managed);
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(managed.clone()));
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("app".to_string());
            setting.package_manager = "auto".to_string();
        });

        let rows = list_local(app);
        let local_row = rows
            .iter()
            .find(|row| row.source == CoreSource::Local)
            .expect("local row");
        assert!(local_row.present && !local_row.active);
        assert_eq!(local_row.package_manager.as_deref(), Some("pnpm"));
        assert_eq!(local_row.version, version);
        assert_eq!(active_source(app), CoreSource::App);

        let expected = resolve_local_pnpm_core(app, None, None).unwrap();
        let mismatch_version =
            resolve_local_pnpm_core(app, Some("9.9.9"), None).unwrap_err();
        assert!(
            mismatch_version.starts_with("CORE_SWITCH_CHANGED:"),
            "{mismatch_version}"
        );
        let mismatch_dir =
            resolve_local_pnpm_core(app, None, Some("/wrong/core/path")).unwrap_err();
        assert!(
            mismatch_dir.starts_with("CORE_SWITCH_CHANGED:"),
            "{mismatch_dir}"
        );
        let parsed = semver::Version::parse(&version).unwrap();
        let changed_version = format!(
            "{}.{}.{}",
            parsed.major,
            parsed.minor,
            parsed.patch + 1
        );
        std::fs::write(
            local_pkg.join("package.json"),
            format!(r#"{{"name":"@deepseek-ai/dsh","version":"{changed_version}"}}"#),
        )
        .unwrap();
        let error = apply_local_pnpm_switch(app, &expected).unwrap_err();
        assert!(
            error.message.starts_with("CORE_SWITCH_CHANGED:"),
            "{}",
            error.message
        );
        assert!(error.rollback_ok);
        let rolled_back = config::get_store_dat_setting(app);
        assert_eq!(rolled_back.active_core.as_deref(), Some("app"));
        assert_eq!(rolled_back.package_manager, "auto");
        assert_eq!(
            config::dependencies::read_mapping(app).get(config::dependencies::DEP_DSH),
            Some(Some(managed.clone()))
        );

        std::fs::write(
            local_pkg.join("package.json"),
            format!(r#"{{"name":"@deepseek-ai/dsh","version":"{version}"}}"#),
        )
        .unwrap();
        let expected = resolve_local_pnpm_core(app, None, None).unwrap();
        let (switched, _value) = apply_local_pnpm_switch(app, &expected).unwrap();
        assert_eq!(switched.source, CoreSource::Local);
        assert!(switched.active);
        assert_eq!(switched.package_manager.as_deref(), Some("pnpm"));
        assert_eq!(active_source(app), CoreSource::Local);
        let setting = config::get_store_dat_setting(app);
        assert_eq!(setting.active_core.as_deref(), Some("local"));
        assert_eq!(setting.package_manager, "pnpm");
        assert_eq!(
            config::dependencies::read_mapping(app).get(config::dependencies::DEP_DSH),
            Some(Some(managed.clone()))
        );
        assert_eq!(
            crate::service::core::active_dsh_binary(app),
            local_pkg.join("lib/bin.js")
        );
        assert!(config::core_entry_exists(&config::dsh_binary_at(
            &managed, app
        )));

        crate::service::download::record_dsh_mapping(app);
        assert_eq!(
            config::dependencies::read_mapping(app).get(config::dependencies::DEP_DSH),
            Some(Some(managed.clone()))
        );
        assert_eq!(active_source(app), CoreSource::Local);
        assert_eq!(
            crate::service::core::active_dsh_binary(app),
            local_pkg.join("lib/bin.js")
        );

        std::fs::remove_dir_all(&pnpm_home).unwrap();
        let error = resolve_local_pnpm_core(app, None, None).unwrap_err();
        assert!(
            error.starts_with("CORE_LOCAL_PNPM_NOT_FOUND:"),
            "{error}"
        );
    }

}
