//! "Update from source", for the copy installed on the PC where the project folder lives.
//!
//! The app calls [`set_root_from_manifest`] once with `CARGO_MANIFEST_DIR` of `app/src-tauri`
//! (the project folder is two parents up). If that folder still has `tools/updater.ps1`, Settings can rebuild
//! and reinstall from it. On any other PC the folder does not exist, so the option never appears.
//! Nothing here touches the network.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

static ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The app's project folder, the one that holds `app` and `tools`. Call once from the app, next to `configure`.
pub fn set_root(root: impl Into<PathBuf>) {
    *ROOT.lock().expect("update root") = Some(root.into());
}

/// The project folder two levels above `manifest_dir` (`app/src-tauri`'s `CARGO_MANIFEST_DIR`).
///
/// `\` is turned into `/` first. An Android build made on Windows bakes in a `C:\...` path, and on the
/// phone `\` is not a separator, so `Path::parent` is empty. Calling `.expect` on that used to abort the
/// process before the window opened.
pub fn manifest_project_root(manifest_dir: &str) -> Result<PathBuf, String> {
    let normalized = manifest_dir.replace('\\', "/");
    Path::new(&normalized)
        .parent()
        .and_then(|p| p.parent())
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .ok_or_else(|| format!("the project folder is not two levels above the build path {manifest_dir}"))
}

/// Remember the project folder when it still has `tools/updater.ps1`. Otherwise return the reason and
/// leave updating from source off. This does not panic: a phone has no project folder.
pub fn set_root_from_manifest(manifest_dir: &str) -> Result<(), String> {
    let root = manifest_project_root(manifest_dir)?;
    let updater = root.join("tools").join("updater.ps1");
    if !updater.is_file() {
        return Err(format!(
            "no project updater at {}; updating from source stays off",
            root.display()
        ));
    }
    set_root(root);
    Ok(())
}

#[derive(serde::Serialize)]
pub struct UpdateInfo {
    /// The project folder is present, so updating from it is possible.
    pub available: bool,
    /// The source has changed since this copy was built.
    pub newer: bool,
    /// When this copy was built and when the source last changed, in seconds since 1970.
    pub built: u64,
    pub changed: u64,
}

fn project_root() -> Option<PathBuf> {
    let guard = ROOT.lock().expect("update root");
    let root = guard.as_ref()?.clone();
    root.join("tools").join("updater.ps1").is_file().then_some(root)
}

fn modified(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn newest(dir: &Path, depth: u8) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut best = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let time = if path.is_dir() {
            if depth == 0 { 0 } else { newest(&path, depth - 1) }
        } else {
            modified(&path)
        };
        best = best.max(time);
    }
    best
}

pub fn info() -> UpdateInfo {
    let Some(root) = project_root() else {
        return UpdateInfo { available: false, newer: false, built: 0, changed: 0 };
    };
    let app = root.join("app");
    let built = std::env::current_exe().map(|p| modified(&p)).unwrap_or(0);
    let mut changed = 0;
    for dir in ["src", "static", "src-tauri/src", "src-tauri/capabilities"] {
        changed = changed.max(newest(&app.join(dir), 6));
    }
    for file in ["package.json", "src-tauri/tauri.conf.json", "src-tauri/Cargo.toml"] {
        changed = changed.max(modified(&app.join(file)));
    }
    UpdateInfo { available: true, newer: built > 0 && changed > built + 5, built, changed }
}

/// Open the updater window (tools/updater.ps1). It rebuilds the app, installs it and opens it again.
pub fn start() -> bool {
    let Some(root) = project_root() else { return false };
    let script = root.join("tools").join("updater.ps1");
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]).arg(&script);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().is_ok()
}

/// The phone app this PC can hand to a paired phone. `apk/<slug>-latest.apk` in the project folder,
/// and only when build-apk.bat recorded that the file is this same version.
pub fn phone_app() -> Option<PathBuf> {
    let apk = project_root()?.join("apk");
    let slug = crate::app().slug;
    let version = std::fs::read_to_string(apk.join(format!("{slug}-latest.version"))).ok()?;
    (version.trim() == crate::app().version).then(|| apk.join(format!("{slug}-latest.apk"))).filter(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_build_path_has_a_project_folder_on_unix_too() {
        let manifest = r"C:\Users\Owner\Documents\fuwa-focus\app\src-tauri";
        // On a phone this is one path component, and `.parent().and_then(parent).expect(...)` aborts.
        let naive = Path::new(manifest).parent().and_then(|p| p.parent());
        if cfg!(unix) {
            assert!(naive.is_none());
        }
        let root = manifest_project_root(manifest).unwrap();
        assert_eq!(root, Path::new("C:/Users/Owner/Documents/fuwa-focus"));
        let err = set_root_from_manifest(manifest).unwrap_err();
        assert!(err.contains("updating from source stays off"), "{err}");
    }

    #[test]
    fn manifest_root_is_two_levels_up() {
        assert_eq!(
            manifest_project_root("/work/fuwa-focus/app/src-tauri").unwrap(),
            Path::new("/work/fuwa-focus")
        );
        assert!(manifest_project_root("src-tauri").is_err());
    }

    #[test]
    fn phone_app_follows_the_slug_and_version() {
        let slug = crate::app().slug;
        let version = crate::app().version;
        let root = std::env::temp_dir().join(format!("fuwa-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("tools")).unwrap();
        std::fs::write(root.join("tools").join("updater.ps1"), "rem\n").unwrap();
        let apk = root.join("apk");
        std::fs::create_dir_all(&apk).unwrap();
        std::fs::write(apk.join(format!("{slug}-latest.version")), format!("{version}\n")).unwrap();
        std::fs::write(apk.join(format!("{slug}-latest.apk")), b"apk").unwrap();
        std::fs::write(apk.join("other-latest.version"), version).unwrap();
        std::fs::write(apk.join("other-latest.apk"), b"nope").unwrap();
        set_root(&root);

        let got = phone_app().unwrap();
        assert_eq!(got.file_name().unwrap().to_str().unwrap(), format!("{slug}-latest.apk"));

        std::fs::write(apk.join(format!("{slug}-latest.version")), "0.0.0\n").unwrap();
        assert!(phone_app().is_none());

        std::fs::remove_file(root.join("tools").join("updater.ps1")).unwrap();
        assert!(phone_app().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
