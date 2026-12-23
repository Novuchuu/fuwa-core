//! The app's saved data, as one file in its own private data folder (Android and desktop alike).
//! Only this app can read it. It replaces the web view's storage, which is small (about 5 MB on many
//! devices) and fails silently when full.
//!
//! Saving never leaves a half-written file: the new data goes to `state.json.tmp` first, the current
//! file becomes `state.prev.json`, then the new one takes its place. If the app is stopped part-way,
//! the next start reads whichever complete copy is there.

use std::path::Path;
use std::sync::Mutex;

/// Far more than years of notes need; a cap still keeps a runaway write from filling the phone.
pub const MAX_BYTES: usize = 64_000_000;
const NOW: &str = "state.json";
const PREV: &str = "state.prev.json";
const TMP: &str = "state.json.tmp";

/// One save at a time, so two quick saves can't trip over each other's temporary file.
static WRITING: Mutex<()> = Mutex::new(());

/// The saved data, or None on a first start (nothing saved yet). Falls back to the previous copy if the
/// current one is missing or empty, which only happens if a save was cut short.
fn read_file(dir: &Path, name: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(dir.join(name)) {
        Ok(text) if !text.trim().is_empty() && text.len() <= MAX_BYTES => Ok(Some(text)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn read(dir: &Path) -> Result<Option<String>, String> {
    if let Some(text) = read_file(dir, NOW)? {
        return Ok(Some(text));
    }
    let prev = read_file(dir, PREV)?;
    let tmp = read_file(dir, TMP)?;
    let tmp = tmp.filter(|t| serde_json::from_str::<serde_json::Value>(t).is_ok());
    match (tmp, prev) {
        (Some(t), _) => Ok(Some(t)),
        (None, Some(p)) => Ok(Some(p)),
        (None, None) => Ok(None),
    }
}

pub fn write(dir: &Path, data: &str) -> Result<(), String> {
    if data.trim().is_empty() || data.len() > MAX_BYTES {
        return Err("nothing to save, or far too much".into());
    }
    let _one_at_a_time = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(TMP);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        /* Make sure it is really on the disk before the old copy is moved aside. */
        f.sync_all().map_err(|e| e.to_string())?;
    }
    let now = dir.join(NOW);
    if now.exists() {
        std::fs::rename(&now, dir.join(PREV)).map_err(|e| e.to_string())?;
    }
    if let Err(e) = std::fs::rename(&tmp, &now) {
        let prev = dir.join(PREV);
        if !now.exists() && prev.exists() {
            let _ = std::fs::rename(&prev, &now);
        }
        return Err(e.to_string());
    }
    Ok(())
}

/// A small file of its own next to the saved data (the notes being written: draft.json). Written the same
/// careful way: a temporary copy first, then put in place, so a crash mid-write leaves the last good one.
pub const DRAFT: &str = "draft.json";
const DRAFT_MAX: usize = 2_000_000;

pub fn read_small(dir: &Path, name: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(dir.join(name)) {
        Ok(text) if !text.trim().is_empty() && text.len() <= DRAFT_MAX => Ok(Some(text)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn write_small(dir: &Path, name: &str, data: &str) -> Result<(), String> {
    if data.len() > DRAFT_MAX {
        return Err("far too much".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.tmp"));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())
}

/// Free space left where the data lives, in bytes, or None if this device won't say. Used to warn well
/// before saving could fail. Android and other Unix systems ask statvfs; Windows asks GetDiskFreeSpaceExW.
#[cfg(unix)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a valid NUL-terminated string and `st` is a writable statvfs for the call to fill.
    if unsafe { libc::statvfs(path.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

#[cfg(windows)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free: u64 = 0;
    // SAFETY: `wide` is NUL-terminated and outlives the call; `free` is a writable u64.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free as *mut u64), None, None) }.ok()?;
    Some(free)
}

#[cfg(not(any(unix, windows)))]
pub fn free_space(_dir: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fuwa-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn saves_reads_and_keeps_the_previous_copy() {
        let dir = temp("rw");
        assert_eq!(read(&dir).unwrap(), None);
        write(&dir, "{\"a\":1}").unwrap();
        write(&dir, "{\"a\":2}").unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("{\"a\":2}"));
        assert_eq!(std::fs::read_to_string(dir.join(PREV)).unwrap(), "{\"a\":1}");
        assert!(!dir.join(TMP).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cut_short_save_falls_back_to_the_previous_copy() {
        let dir = temp("cut");
        write(&dir, "{\"a\":1}").unwrap();
        write(&dir, "{\"a\":2}").unwrap();
        /* As if the app stopped after moving the current copy aside, before the new one was in place. */
        std::fs::remove_file(dir.join(NOW)).unwrap();
        std::fs::write(dir.join(TMP), "{\"a\":").unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("{\"a\":1}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_complete_tmp_is_used_when_the_current_copy_is_missing() {
        let dir = temp("tmp-ok");
        write(&dir, "{\"a\":1}").unwrap();
        write(&dir, "{\"a\":2}").unwrap();
        std::fs::remove_file(dir.join(NOW)).unwrap();
        std::fs::write(dir.join(TMP), "{\"a\":2}").unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("{\"a\":2}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_free_space() {
        let dir = temp("free");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(free_space(&dir).is_some_and(|n| n > 0));
        assert_eq!(free_space(&dir.join("not-there")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_empty_or_huge_data() {
        let dir = temp("limits");
        assert!(write(&dir, "").is_err());
        assert!(write(&dir, "   ").is_err());
        assert!(write(&dir, &"x".repeat(MAX_BYTES + 1)).is_err());
        assert_eq!(read(&dir).unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
