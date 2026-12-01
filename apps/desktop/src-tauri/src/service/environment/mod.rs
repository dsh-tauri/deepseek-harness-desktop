//! 运行时环境依赖：node / pnpm / @deepseek-ai/dsh（Windows 另加 Git）。
//!
//! 每个环境只暴露两个入口：`version()` 读当前可用版本，`ensure()` 在启动期补齐。
//! 安装细节（下载、pnpm、校验、映射回写）各自收在实现里，调用方不再按安装类型分支。

mod dsh;
#[cfg(windows)]
mod git;
mod node;
mod pnpm;

pub use dsh::Dsh;
pub use node::Node;
pub use pnpm::Pnpm;

use crate::AppHandle;
use crate::service::download::ProgressTracker;
use async_trait::async_trait;
use std::path::PathBuf;

pub type EnvTracker<'a> = ProgressTracker<'a, tauri_runtime_electron::ElectronRuntime>;

#[async_trait]
pub trait Environment: Send + Sync {
    /// 依赖映射键（见 `config::dependencies`）
    fn key(&self) -> &'static str;
    fn title(&self) -> &'static str;
    /// 托管安装根
    fn install_path(&self, app: &AppHandle) -> PathBuf;
    /// 当前可用版本（系统环境满足或托管目录里已装）
    fn version(&self, app: &AppHandle) -> Option<String>;
    /// 是否已就绪：系统合规版本存在，或托管目录可用
    fn installed(&self, app: &AppHandle) -> bool;
    /// 把该依赖当前解析出的安装根写回映射表（系统环境满足 → `null`）
    fn record_mapping(&self, app: &AppHandle);
    /// 安装流程占用的进度阶段数
    fn phases(&self) -> usize;
    /// 启动期唯一入口：缺失或不合规才安装，返回是否真正落盘。
    async fn ensure(
        &self,
        app: &AppHandle,
        target: Option<&str>,
        tracker: &mut EnvTracker<'_>,
    ) -> Result<bool, String>;
}

/// 依赖环境清单（唯一构造点：安装流程与映射回写共用同一组环境）。
pub fn environments() -> Vec<Box<dyn Environment>> {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut environments: Vec<Box<dyn Environment>> =
        vec![Box::new(Node), Box::new(Pnpm), Box::new(Dsh)];
    #[cfg(windows)]
    environments.push(Box::new(git::Git));
    environments
}

/// 回写全部依赖的映射（幂等；内容未变化时不落盘）。
pub fn record_mappings(app: &AppHandle) {
    for environment in environments() {
        environment.record_mapping(app);
    }
}

/// 安装流程的总进度阶段数
pub fn total_phases() -> usize {
    environments()
        .iter()
        .map(|environment| environment.phases())
        .sum()
}
