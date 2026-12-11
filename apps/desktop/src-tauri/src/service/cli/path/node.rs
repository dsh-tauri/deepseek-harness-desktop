//! 本机 Node 运行时探测：PATH 上版本兼容、且不是 GUI 子系统 Electron 的 node。
//!
//! 随包 Electron 是 GUI 镜像、进程没有控制台，它拉起的 `.cmd` 垫片与 pnpm 的
//! `shell: true` 子进程会被 Windows 各建一个可见控制台（issue #1739）。本机已有
//! 兼容 Node 时优先复用它，工具树就留在调用方已有的（隐藏）控制台里。

use std::path::{Path, PathBuf};

use crate::config::{node_version_compatible, probe_node_runtime};

/// 单个候选可执行文件的探测结果（版本号、是否 Electron）；测试可注入。
type RuntimeProbe<'a> = dyn Fn(&Path) -> Option<(String, bool)> + 'a;

/// PATH 上第一个版本兼容、且不是 Electron 的原生 node（排除本应用 shim 目录）。
pub fn find_user_node(bin_dir: &Path) -> Option<PathBuf> {
    find_user_node_from(bin_dir, &path_dirs(), &probe_node_runtime)
}

fn path_dirs() -> Vec<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect()
}

pub(crate) fn find_user_node_from(
    bin_dir: &Path,
    dirs: &[PathBuf],
    probe: &RuntimeProbe<'_>,
) -> Option<PathBuf> {
    let shim_dir = absolute(bin_dir);
    dirs.iter()
        .filter(|dir| !dir.as_os_str().is_empty())
        .filter(|dir| absolute(dir) != shim_dir)
        .map(|dir| dir.join(node_file_name()))
        .filter(|candidate| candidate.is_file())
        .find(|candidate| {
            probe(candidate).is_some_and(|(version, electron)| {
                !electron && node_version_compatible(&version)
            })
        })
}

fn node_file_name() -> &'static str {
    if cfg!(windows) {
        "node.exe"
    } else {
        "node"
    }
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dsh-user-node-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn stub(dir: &Path) -> PathBuf {
        let path = dir.join(node_file_name());
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(&path, b"stub").unwrap();
        path
    }

    #[test]
    fn skips_the_shim_dir_and_incompatible_versions() {
        let root = scratch("pick");
        let bin = root.join("bin");
        let legacy = root.join("legacy");
        let modern = root.join("modern");
        stub(&bin);
        stub(&legacy);
        let picked = stub(&modern);
        let probe = |path: &Path| {
            if path.starts_with(&legacy) {
                Some(("18.20.0".to_string(), false))
            } else if path.starts_with(&modern) {
                Some(("24.11.0".to_string(), false))
            } else {
                Some(("24.11.0".to_string(), false))
            }
        };
        let dirs = vec![bin.clone(), legacy.clone(), modern.clone()];
        assert_eq!(find_user_node_from(&bin, &dirs, &probe), Some(picked));
    }

    #[test]
    fn rejects_electron_and_odd_majors() {
        let root = scratch("reject");
        let bin = root.join("bin");
        let electron = root.join("electron");
        let odd = root.join("odd");
        stub(&bin);
        stub(&electron);
        stub(&odd);
        let probe = |path: &Path| {
            if path.starts_with(&electron) {
                Some(("24.11.0".to_string(), true))
            } else {
                Some(("23.4.0".to_string(), false))
            }
        };
        assert_eq!(
            find_user_node_from(&bin, &[bin.clone(), electron.clone(), odd], &probe),
            None
        );
    }

    #[test]
    fn accepts_the_22_19_line_and_rejects_below_it() {
        let root = scratch("line");
        let bin = root.join("bin");
        let ok = root.join("ok");
        stub(&bin);
        let picked = stub(&ok);
        let probe = |_: &Path| Some(("22.19.0".to_string(), false));
        assert_eq!(find_user_node_from(&bin, &[bin.clone(), ok], &probe), Some(picked));

        let probe = |_: &Path| Some(("22.18.0".to_string(), false));
        assert_eq!(find_user_node_from(&bin, &[bin.clone()], &probe), None);
    }
}
