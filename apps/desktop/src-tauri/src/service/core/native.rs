use std::path::{Path, PathBuf};

pub(crate) fn prepare_native_bridge(bin_dir: &Path) -> Result<PathBuf, String> {
    let path = bin_dir.join("asar-native.cjs");
    let source = concat!(
        r#"
{
  const process = require('node:process');
  // 工具子进程必须关掉 Electron 的 asar 垫片（issue #1739）：垫片把任何含
  // `.asar` 的路径当归档，工具在这种路径下建目录只剩 ENOTDIR。本进程启动时
  // 已按旧环境完成 asar 初始化，改这个变量只影响后代，归档核心照旧可读。
  if (process.platform === 'win32')
    process.env.ELECTRON_NO_ASAR = '1';
  const match = process.argv[1]?.match(/^(.*?\.asar)(?:[\\/]|$)/i);
  if (match) {
    const archive = require('node:path').resolve(match[1]);
    const stat = require('original-fs').statSync(archive);
    const hash = require('node:crypto').createHash('sha256')
      .update(JSON.stringify([archive, stat.size, stat.mtimeMs, process.versions.electron, process.arch]))
      .update(require('node:fs').readFileSync(__filename)).digest('hex');
    process.env.DSH_CORE_ARCHIVE = archive;
    process.env.DSH_CORE_NATIVE_CACHE = require('node:path').join(__dirname, '.asar-native', hash);
  }
}
"#,
        include_str!("asar-native.cjs")
    );
    if std::fs::read_to_string(&path).ok().as_deref() != Some(source) {
        std::fs::create_dir_all(bin_dir)
            .and_then(|_| std::fs::write(&path, source))
            .map_err(|error| format!("CORE_NATIVE_BOOTSTRAP_WRITE_FAILED: {error}"))?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_preload_initializes_archive_cache_before_registering_hooks() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/electron");
        let Ok(electron) = electron_rs::electron_binary(&root) else {
            return;
        };
        let scratch = tempfile::tempdir().unwrap();
        let archive = scratch.path().join("core.asar");
        std::fs::create_dir_all(&archive).unwrap();
        let bootstrap = prepare_native_bridge(&scratch.path().join("bin")).unwrap();
        let mut command = std::process::Command::new(electron);
        command
            .env("ELECTRON_RUN_AS_NODE", "1")
            .env_remove("DSH_CORE_ARCHIVE")
            .env_remove("DSH_CORE_NATIVE_CACHE")
            .env_remove("NODE_OPTIONS")
            .env_remove("ELECTRON_NO_ASAR")
            .arg("--require").arg(bootstrap)
            .args(["--eval", "process.stdout.write(JSON.stringify([process.env.DSH_CORE_ARCHIVE,process.env.DSH_CORE_NATIVE_CACHE,process.env.ELECTRON_NO_ASAR??null]))"])
            .arg(archive.join("entry.js"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let paths: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
        // macOS 的 /var 是指向 /private/var 的符号链接，Electron 回传的 argv 路径可能是
        // 解析后的写法，按规范路径比较才能两边对上。
        assert_eq!(
            dunce::canonicalize(Path::new(paths[0].as_str().unwrap())).unwrap(),
            dunce::canonicalize(&archive).unwrap()
        );
        // 预加载只给后代关 asar 垫片（issue #1739）：Windows 进程本身与其它平台保持原样。
        assert_eq!(paths[2].as_str(), cfg!(windows).then_some("1"));
        let cache = Path::new(paths[1].as_str().unwrap());
        assert_eq!(cache.file_name().unwrap().len(), 64);
        let cache_root = cache.parent().unwrap();
        assert_eq!(
            cache_root.file_name().unwrap(),
            std::ffi::OsStr::new(".asar-native")
        );
        assert_eq!(
            dunce::canonicalize(cache_root.parent().unwrap()).unwrap(),
            dunce::canonicalize(scratch.path().join("bin")).unwrap()
        );
    }
}
