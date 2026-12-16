use std::path::{Path, PathBuf};

const URI_FILE: &str = "away.uri";
const PATH_FILE: &str = "away.path";
const SNAP_FILE: &str = "away.snapshots";

#[derive(Debug, Clone)]
pub enum Target {
    Path(PathBuf),
    Uri(String),
}

pub fn target(dir: &Path) -> Option<Target> {
    if let Some(uri) = read_text(dir, URI_FILE) {
        if uri.starts_with("content://") {
            return Some(Target::Uri(uri));
        }
    }
    read_text(dir, PATH_FILE).and_then(|p| {
        let path = PathBuf::from(p);
        if path.as_os_str().is_empty() || !path.is_absolute() {
            None
        } else {
            Some(Target::Path(path))
        }
    })
}

pub fn display_label(dir: &Path) -> String {
    if let Some(uri) = read_text(dir, URI_FILE) {
        if uri.starts_with("content://") {
            return short_uri(&uri);
        }
    }
    read_text(dir, PATH_FILE).unwrap_or_default()
}

pub fn clear(dir: &Path) -> Result<(), String> {
    let _ = std::fs::remove_file(dir.join(PATH_FILE));
    let _ = std::fs::remove_file(dir.join(URI_FILE));
    Ok(())
}

pub fn set_path(dir: &Path, path: &str) -> Result<(), String> {
    let chosen = PathBuf::from(path);
    if !chosen.is_absolute() {
        return Err("Choose a folder on this device.".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    write_text(dir, PATH_FILE, path)?;
    let _ = std::fs::remove_file(dir.join(URI_FILE));
    Ok(())
}

pub fn set_uri(dir: &Path, uri: &str) -> Result<(), String> {
    if !uri.starts_with("content://") {
        return Err("That folder link isn't valid.".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    write_text(dir, URI_FILE, uri)?;
    let _ = std::fs::remove_file(dir.join(PATH_FILE));
    Ok(())
}

pub fn snapshot_keep(dir: &Path) -> usize {
    read_text(dir, SNAP_FILE)
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
        .min(20)
}

pub fn set_snapshot_keep(dir: &Path, n: usize) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if n == 0 {
        let _ = std::fs::remove_file(dir.join(SNAP_FILE));
        return Ok(());
    }
    write_text(dir, SNAP_FILE, &n.to_string())
}

fn read_text(dir: &Path, name: &str) -> Option<String> {
    let t = std::fs::read_to_string(dir.join(name)).ok()?;
    let t = t.trim().to_string();
    if t.is_empty() { None } else { Some(t) }
}

fn write_text(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    std::fs::write(dir.join(name), text).map_err(|e| e.to_string())
}

fn short_uri(uri: &str) -> String {
    if uri.len() <= 48 {
        return uri.to_string();
    }
    format!("{}…{}", &uri[..24], &uri[uri.len() - 16..])
}