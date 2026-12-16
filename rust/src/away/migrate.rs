use super::store;
use std::fs;
use std::path::{Path, PathBuf};

/// Top-level `fuwa-*.bin` in the Fuwa root that open with this app's key → this app's subfolder.
pub fn legacy_bins_path(sync_dir: &Path, root: &Path, app_dir: &Path) -> Result<(), String> {
    let Some(key) = super::read_key_for_migrate(sync_dir) else {
        return Ok(());
    };
    let Ok(rd) = fs::read_dir(root) else {
        return Ok(());
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_legacy_bin_name(&name) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if super::opens_with_key(&key, &bytes) {
            let dest = app_dir.join(&name);
            move_file(&path, &dest)?;
        }
    }
    Ok(())
}

fn is_legacy_bin_name(name: &str) -> bool {
    name.starts_with("fuwa-")
        && name.ends_with(".bin")
        && !name.contains(".tmp")
        && name
            .strip_prefix("fuwa-")
            .and_then(|s| s.strip_suffix(".bin"))
            .is_some_and(|id| !id.is_empty() && id.len() <= 40)
}

fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        let _ = fs::remove_file(from);
        return Ok(());
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(from, to).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(from);
            Ok(())
        }
    }
}

pub(crate) fn app_path_for_slug(root: &Path, slug: &str) -> PathBuf {
    root.join(store::app_subdir(slug))
}