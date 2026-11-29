//! renderer 一行导出补丁：给活动核心的 `dsh-client-ui-renderer` 补上 `SlotOutlet` 导出。
//!
//! 官方 renderer 的客户端产物实现了任意槽渲染（`function SlotOutlet({slotKey,...})`），
//! 却只导出 `SlotRegistry` / `apply` / `inject`；`dsh-tauri-ui` 的设置侧边栏依赖该导出，
//! 缺了只能整体降级为官方设置 dialog——issue #1643 日志里的 `renderer patch missing`
//! 就是这条降级路径，「打开设置」点了没反应即出于此。补丁在工厂函数返回
//! `module.exports` 之前插入一条 `exports.SlotOutlet=SlotOutlet;`。
//!
//! 锚点取**最后一个** `return module.exports`：当前产物是压缩后的
//! `...exports.inject=inject;return module.exports}});`，整份文件只有工厂尾部这一处；
//! 老的非压缩布局（`\treturn module.exports;` 独占一行）同样命中。插入前确认产物里
//! 真的声明了 `SlotOutlet`，否则宁可不打，也绝不插入一条引用未定义标识符的语句。
//!
//! 目标永远是**活动核心**：本地核心（npm 全局安装）与托管目录核心都是普通目录，
//! 直接改写即可。asar 核心只读、`std::fs` 也穿不过归档，跳过并告警——随包核心由
//! pkg 仓库自身产出，补丁在那里生效。
//!
//! 幂等：已含导出即跳过，上游正式导出后本模块自动退休。容错：文件缺失或锚点因
//! 上游布局变更而找不到时只告警，不阻断启动；插件侧另有降级兜底。

use std::fs;
use std::path::{Path, PathBuf};

use crate::AppHandle;

/// 工厂返回锚点：取最后一个出现位置，插在它前面。
const ANCHOR_KEYWORD: &str = "return module.exports";

/// `SlotOutlet` 的声明形态（压缩产物保留函数名，其它打包器可能落成变量声明）。
const DECLARATIONS: [&str; 4] = [
    "function SlotOutlet(",
    "const SlotOutlet=",
    "var SlotOutlet=",
    "let SlotOutlet=",
];

/// 客户端入口候选：上游打包产物在 `lib/client.js`，其余布局按优先级兜底。
const CLIENT_ENTRIES: [&str; 3] = ["lib/client.js", "dist/client.js", "client.js"];

/// 单条 renderer client.js 内容的补丁结果。
#[derive(Debug, PartialEq, Eq)]
enum PatchOutcome {
    /// 已含 `exports.SlotOutlet`，无需补丁（本补丁已生效或上游官方导出）。
    AlreadyPatched,
    /// 产物里没有 `SlotOutlet` 声明，插了只会引用未定义标识符，跳过。
    NoImplementation,
    /// 锚点缺失（上游布局变更），跳过；插件降级兜底，不阻断。
    AnchorMissing,
    /// 已插入导出行，携带补丁后的完整内容。
    Patched(String),
}

fn declares_slot_outlet(source: &str) -> bool {
    DECLARATIONS.iter().any(|pattern| source.contains(pattern))
}

/// 插入点前一个非空白字符不是语句边界时补一个分号，避免 `foo()exports.X=...`
/// 这种把两条语句粘成一条的坏行。
fn needs_separator(source: &str, at: usize) -> bool {
    !matches!(
        source[..at].chars().rev().find(|c| !c.is_whitespace()),
        None | Some(';' | '}' | '{')
    )
}

/// 幂等补丁逻辑的纯函数部分（便于单测，不触碰文件系统）。
fn patch_source(source: &str) -> PatchOutcome {
    if source.contains("exports.SlotOutlet") {
        return PatchOutcome::AlreadyPatched;
    }
    let Some(at) = source.rfind(ANCHOR_KEYWORD) else {
        return PatchOutcome::AnchorMissing;
    };
    if !declares_slot_outlet(source) {
        return PatchOutcome::NoImplementation;
    }
    let separator = if needs_separator(source, at) { ";" } else { "" };
    let mut patched = source.to_string();
    patched.insert_str(at, &format!("{separator}exports.SlotOutlet=SlotOutlet;"));
    PatchOutcome::Patched(patched)
}

/// 某个安装根下 renderer 的客户端入口（取第一个真实存在的候选）。
fn client_js(root: &Path) -> Option<PathBuf> {
    let package = root.join("node_modules/@deepseek-ai/dsh-client-ui-renderer");
    CLIENT_ENTRIES
        .iter()
        .map(|entry| package.join(entry))
        .find(|path| path.is_file())
}

fn patch_file(client_js: &Path) -> Result<(), String> {
    let source = fs::read_to_string(client_js)
        .map_err(|e| format!("RENDERER_PATCH_READ: {} failed: {e}", client_js.display()))?;
    match patch_source(&source) {
        PatchOutcome::AlreadyPatched => {
            log::info!("renderer already exports SlotOutlet, skip patch");
        }
        PatchOutcome::NoImplementation => {
            log::info!(
                "renderer client.js declares no SlotOutlet, skip patch: {}",
                client_js.display()
            );
        }
        PatchOutcome::AnchorMissing => {
            log::warn!(
                "renderer client.js anchor missing, skip SlotOutlet patch — plugin degrades to official settings dialog: {}",
                client_js.display()
            );
        }
        PatchOutcome::Patched(patched) => {
            // 先写同目录临时文件再替换：`fs::write` 会先截断，磁盘满/配额不足时留下
            // 空文件或半截脚本，而启动只记告警继续，下次启动也补不回来。符号链接
            // （档案 → 活动核心）解析到真实目标再写，链接本身保留。
            let target = fs::canonicalize(client_js).unwrap_or_else(|_| client_js.to_path_buf());
            crate::service::plugin::write_file_atomically(&target, &patched)
                .map_err(|e| format!("RENDERER_PATCH_WRITE: {} failed: {e}", target.display()))?;
            log::info!("renderer SlotOutlet export patched: {}", target.display());
        }
    }
    Ok(())
}

/// 对活动核心的 renderer 客户端入口应用补丁（幂等，最佳努力）。
///
/// 先打档案目录：web 应用按档案的 `node_modules` 解析该模块，那里通常是指向活动
/// 核心的链接（写穿即改到核心文件），也可能是旧版本留下的真实副本。再打核心目录
/// 本身，覆盖没有档案链接的布局；asar 核心只读，那一份跳过。
pub(crate) fn apply(app_handle: &AppHandle) -> Result<(), String> {
    let core_dir = crate::service::core::active_core_dir(app_handle);
    let archived = crate::config::core_archive_in(&core_dir).is_some();
    if archived {
        log::info!(
            "renderer SlotOutlet patch skipped for the core archive: {}",
            core_dir.display()
        );
    }
    let profile = crate::service::plugin::profile_dir(app_handle);
    let mut patched = false;
    for root in [Some(profile), (!archived).then_some(core_dir)].into_iter().flatten() {
        if let Some(client_js) = client_js(&root) {
            patch_file(&client_js)?;
            patched = true;
        }
    }
    if !patched {
        log::info!("renderer client.js not found, skip SlotOutlet patch");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.2.2-rc.5 产物尾部（压缩，工厂返回与 `}});` 同行）。
    const MINIFIED: &str = "window.__ModuleLoader__.load({id:`@deepseek-ai/dsh-client-ui-renderer`,factory:require=>{var module={exports:{}};var exports=module.exports;function SlotOutlet({slotKey,ownerProps,opts}){return null}exports.SlotRegistry=SlotRegistry;exports.apply=apply;exports.inject=inject;return module.exports}});\n//# sourceMappingURL=client.js.map";

    /// 老的非压缩布局（`return` 独占一行、带分号）。
    const FORMATTED: &str = "\t\tfunction SlotOutlet({ slotKey }) { return null }\n\t\t//#endregion\n\t\texports.apply = apply;\n\t\texports.inject = inject;\n\t\treturn module.exports;\n\t}\n});\n";

    #[test]
    fn patch_inserts_export_before_the_factory_return() {
        match patch_source(MINIFIED) {
            PatchOutcome::Patched(patched) => {
                assert!(patched.contains(
                    "exports.inject=inject;exports.SlotOutlet=SlotOutlet;return module.exports}});"
                ));
                assert!(!patched.contains(";;"));
            }
            other => panic!("expected Patched, got {other:?}"),
        }
    }

    #[test]
    fn patch_matches_the_formatted_layout() {
        match patch_source(FORMATTED) {
            PatchOutcome::Patched(patched) => {
                assert!(patched.contains(
                    "\t\texports.inject = inject;\n\t\texports.SlotOutlet=SlotOutlet;return module.exports;\n"
                ));
            }
            other => panic!("expected Patched, got {other:?}"),
        }
    }

    #[test]
    fn patch_separates_when_the_previous_statement_has_no_semicolon() {
        let source = "function SlotOutlet(){return null}\nexports.inject = inject\n  return module.exports;";
        match patch_source(source) {
            PatchOutcome::Patched(patched) => {
                assert!(patched.contains("exports.inject = inject\n  ;exports.SlotOutlet=SlotOutlet;return"));
            }
            other => panic!("expected Patched, got {other:?}"),
        }
    }

    #[test]
    fn patch_is_idempotent() {
        let PatchOutcome::Patched(patched) = patch_source(MINIFIED) else {
            panic!("expected Patched");
        };
        assert_eq!(patch_source(&patched), PatchOutcome::AlreadyPatched);
    }

    #[test]
    fn patch_skips_when_anchor_missing() {
        let altered = "function SlotOutlet(){return null}\nexports.apply = apply;\n";
        assert_eq!(patch_source(altered), PatchOutcome::AnchorMissing);
    }

    #[test]
    fn patch_skips_when_the_bundle_declares_no_slot_outlet() {
        let altered = "exports.apply=apply;exports.inject=inject;return module.exports}});";
        assert_eq!(patch_source(altered), PatchOutcome::NoImplementation);
    }

    #[test]
    fn patch_file_replaces_the_bundle_without_leaving_temp_files() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("client.js");
        fs::write(&path, MINIFIED).unwrap();
        patch_file(&path).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("exports.SlotOutlet=SlotOutlet;"));
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn patch_file_writes_through_a_symlink_and_keeps_the_link() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real.js");
        fs::write(&real, MINIFIED).unwrap();
        let link = temp.path().join("client.js");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        patch_file(&link).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(fs::read_to_string(&real).unwrap().contains("exports.SlotOutlet=SlotOutlet;"));
    }

    #[cfg(unix)]
    #[test]
    fn patch_file_keeps_the_original_when_the_target_rejects_writes() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("client.js");
        fs::write(&path, MINIFIED).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(patch_file(&path).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), MINIFIED);
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }
}
