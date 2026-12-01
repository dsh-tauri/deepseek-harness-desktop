mod core;
mod extractor;
pub mod npm;
mod progress;
mod utils;

// 导出公共接口
pub use core::{download_file, ensure_extract, verify_sha256};
// 供核心面板切换版本时使用（跨模块内部接口，不进公共 API）
pub(crate) use core::{remove_dir_with_retry, rename_with_retry};
pub use progress::ProgressTracker;
