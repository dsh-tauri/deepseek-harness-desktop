use std::path::{Path, PathBuf};

pub(crate) const RUNTIME_COMPAT_PATCH_FILENAME: &str = "cordis.desktop-compat.patch.yml";
const RUNTIME_COMPAT_PATCH_CONTENT: &str = include_str!("runtime_compat.patch.yml");

pub(crate) fn sync_layer_at(base: &Path) -> Option<PathBuf> {
    let path = base.join(RUNTIME_COMPAT_PATCH_FILENAME);
    if std::fs::read_to_string(&path).is_ok_and(|current| current == RUNTIME_COMPAT_PATCH_CONTENT) {
        return Some(path);
    }
    if let Err(error) = std::fs::create_dir_all(base) {
        log::warn!(
            "DESKTOP_COMPAT_PATCH_WRITE_FAILED: {}: {error}",
            base.display()
        );
        return None;
    }
    match super::atomic_write::write_patch_layer_atomically(&path, RUNTIME_COMPAT_PATCH_CONTENT) {
        Ok(()) => {
            log::info!("Desktop compatibility layer written: {}", path.display());
            Some(path)
        }
        Err(error) => {
            log::warn!(
                "DESKTOP_COMPAT_PATCH_WRITE_FAILED: {}: {error}",
                path.display()
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn runtime_compat_layer_enables_official_general_settings() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("app-data");
        let path = sync_layer_at(&base).expect("runtime compat layer should be written");
        assert_eq!(path, base.join(RUNTIME_COMPAT_PATCH_FILENAME));
        let entries: Vec<serde_yaml::Value> =
            serde_yaml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["id"].as_str(), Some("ui-settings-general"));
        assert_eq!(entries[0]["disabled"].as_bool(), Some(false));
    }

    #[test]
    fn runtime_compat_layer_leaves_user_patch_and_ds_bot_patch_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("profiles/desktop");
        let ds_bot = profile.join("node_modules/ds-bot");
        fs::create_dir_all(&ds_bot).unwrap();
        let user_patch = "- id: ui-theme\n  config:\n    preference: dark\n";
        let ds_bot_patch = "- id: ui-settings-general\n  disabled: true\n";
        fs::write(profile.join("cordis.patch.yml"), user_patch).unwrap();
        fs::write(ds_bot.join("cordis.patch.yml"), ds_bot_patch).unwrap();
        let base = temp.path().join("app-data");

        let path = sync_layer_at(&base).expect("runtime compat layer should be written");

        assert_eq!(path, base.join(RUNTIME_COMPAT_PATCH_FILENAME));
        assert_eq!(
            fs::read_to_string(profile.join("cordis.patch.yml")).unwrap(),
            user_patch
        );
        assert_eq!(
            fs::read_to_string(ds_bot.join("cordis.patch.yml")).unwrap(),
            ds_bot_patch
        );
    }

    #[test]
    fn runtime_compat_layer_rewrites_only_stale_managed_content() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("app-data");
        fs::create_dir_all(&base).unwrap();
        let path = base.join(RUNTIME_COMPAT_PATCH_FILENAME);
        fs::write(&path, "stale\n").unwrap();

        assert_eq!(sync_layer_at(&base), Some(path.clone()));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            RUNTIME_COMPAT_PATCH_CONTENT
        );
        assert_eq!(sync_layer_at(&base), Some(path));
    }
}
