use crate::AppHandle;
use crate::config;
use std::path::Path;
use std::time::Duration;

const SHARP_WASM_PACKAGE: &str = "@img/sharp-wasm32";
const FALLBACK_TIMEOUT: Duration = Duration::from_secs(45);

fn sharp_version(core_root: &Path) -> Option<String> {
    let modules = core_root.join("node_modules");
    let read =
        |dir: std::path::PathBuf| super::runtime::read_package_version(&dir.join("package.json"));
    if let Some(version) = read(modules.join("sharp")) {
        return Some(version);
    }
    let pnpm = modules.join(".pnpm");
    if let Ok(entries) = std::fs::read_dir(&pnpm) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("@deepseek-ai+dsh-attachment")
                && let Some(version) = read(entry.path().join("node_modules").join("sharp"))
            {
                return Some(version);
            }
        }
    }
    if let Some(version) = read(pnpm.join("node_modules").join("sharp")) {
        return Some(version);
    }
    std::fs::read_dir(&pnpm)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("sharp@"))
        .find_map(|entry| read(entry.path().join("node_modules").join("sharp")))
}

pub(super) fn sharp_fallback_spec(core_root: &Path) -> Option<String> {
    let version = sharp_version(core_root)?;
    let fallback = core_root
        .join("node_modules")
        .join("@img")
        .join("sharp-wasm32");
    let ready = super::runtime::read_package_version(&fallback.join("package.json")).as_deref()
        == Some(version.as_str())
        && fallback.join("index.cjs").is_file();
    (!ready).then(|| format!("{SHARP_WASM_PACKAGE}@{version}"))
}

fn fallback_add_args(spec: &str) -> Vec<String> {
    vec![
        "--save-exact".to_string(),
        spec.to_string(),
        "--config.confirmModulesPurge=false".to_string(),
        "--reporter=append-only".to_string(),
    ]
}

pub(crate) async fn ensure_linux_sharp_fallback(
    app: &AppHandle,
    core_root: &Path,
    registry: &str,
) -> Result<(), String> {
    if !cfg!(target_os = "linux") || config::core_archive_in(core_root).is_some() {
        return Ok(());
    }
    let Some(spec) = sharp_fallback_spec(core_root) else {
        return Ok(());
    };
    log::info!(
        "CORE_SHARP_FALLBACK_INSTALL: installing {spec} in {}",
        core_root.display()
    );
    let args = fallback_add_args(&spec);
    let pnpm = super::install::resolve_pnpm(app)
        .map_err(|error| format!("CORE_SHARP_FALLBACK_FAILED: {spec}: {error}"))?;
    match tokio::time::timeout(
        FALLBACK_TIMEOUT,
        super::install::run_pnpm_add(app, &pnpm, core_root, registry, &args),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Err(format!("CORE_SHARP_FALLBACK_FAILED: {spec}: {error}")),
        Err(_) => {
            let _ = std::fs::remove_file(core_root.join(".core-install.log"));
            return Err(format!(
                "CORE_SHARP_FALLBACK_TIMEOUT: {spec} after {}s",
                FALLBACK_TIMEOUT.as_secs()
            ));
        }
    }
    if let Some(pending) = sharp_fallback_spec(core_root) {
        return Err(format!(
            "CORE_SHARP_FALLBACK_INCOMPLETE: {pending} is still unresolved after install"
        ));
    }
    log::info!("CORE_SHARP_FALLBACK_READY: {spec}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_package(modules: &Path, relative: &str, name: &str, version: &str) {
        let dir = modules.join(relative);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            format!(r#"{{"name":"{name}","version":"{version}"}}"#),
        )
        .unwrap();
    }

    fn write_fallback(core: &Path, version: &str) {
        write_package(
            &core.join("node_modules"),
            "@img/sharp-wasm32",
            "@img/sharp-wasm32",
            version,
        );
        std::fs::write(
            core.join("node_modules/@img/sharp-wasm32/index.cjs"),
            "module.exports = require('./lib/sharp-wasm32.node')",
        )
        .unwrap();
    }

    #[test]
    fn fallback_spec_matches_the_installed_sharp_version() {
        let root = tempfile::tempdir().unwrap();
        write_package(
            &root.path().join("node_modules"),
            "sharp",
            "sharp",
            "0.35.5",
        );
        assert_eq!(
            sharp_fallback_spec(root.path()).as_deref(),
            Some("@img/sharp-wasm32@0.35.5")
        );
        write_fallback(root.path(), "0.35.4");
        assert_eq!(
            sharp_fallback_spec(root.path()).as_deref(),
            Some("@img/sharp-wasm32@0.35.5")
        );
        write_fallback(root.path(), "0.35.5");
        assert_eq!(sharp_fallback_spec(root.path()), None);
    }

    #[test]
    fn fallback_spec_uses_the_pnpm_attachment_consumer_layout() {
        let root = tempfile::tempdir().unwrap();
        let modules = root.path().join("node_modules");
        let pnpm = modules.join(".pnpm");
        write_package(
            &pnpm.join("@deepseek-ai+dsh-attachment_x/node_modules"),
            "sharp",
            "sharp",
            "0.36.0",
        );
        write_package(&pnpm.join("node_modules"), "sharp", "sharp", "0.35.5");
        assert_eq!(
            sharp_fallback_spec(root.path()).as_deref(),
            Some("@img/sharp-wasm32@0.36.0")
        );
    }

    #[test]
    fn fallback_spec_scans_virtual_store_and_skips_without_sharp() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(sharp_fallback_spec(root.path()), None);
        write_package(
            &root
                .path()
                .join("node_modules/.pnpm/sharp@0.35.5/node_modules"),
            "sharp",
            "sharp",
            "0.35.5",
        );
        assert_eq!(
            sharp_fallback_spec(root.path()).as_deref(),
            Some("@img/sharp-wasm32@0.35.5")
        );
    }

    #[test]
    fn fallback_add_is_exact_and_keeps_existing_build_allowlist() {
        let args = fallback_add_args("@img/sharp-wasm32@0.35.5");
        assert_eq!(args[0], "--save-exact");
        assert_eq!(args[1], "@img/sharp-wasm32@0.35.5");
        assert!(
            args.iter()
                .any(|arg| arg == "--config.confirmModulesPurge=false")
        );
        assert!(args.iter().any(|arg| arg == "--reporter=append-only"));
    }
}
