//! Pictures and sounds people add (their own companions, voice clips and background sounds), kept as
//! ordinary files in the app's private data folder, under `mine/`. Only this app can read them.
//!
//! This replaces the web view's IndexedDB, which Android may clear when the phone runs low on space and
//! which the user can't see or back up. The page still decides what each file is for (mine.svelte.ts);
//! this side only stores bytes under a "media key" such as `img:u-ab12cd:open`.
//!
//! - File names are the key written out in hex plus a fixed extension for the file's type, so a key can
//!   never reach outside the folder, and two keys never share a file (even on case-insensitive disks).
//! - A new file is written next to the old one first and only then swapped in, so a cut-off save never
//!   leaves a half-written picture.
//! - Nothing is written if it would leave the device nearly full.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The folder inside the app's data folder.
pub const FOLDER: &str = "mine";
/// Keep at least this much free after a write, so the app's own data file can still be saved.
const RESERVE: u64 = 100_000_000;
/// Media keys are short (`img:` + an 8-letter id + a slot name); anything longer isn't one of ours.
const KEY_MAX: usize = 100;

/// The types a stored file may have, and the extension each is saved with. Anything else is kept as `.bin`
/// with no type (the page checks every sound by playing it before keeping it anyway).
const KINDS: [(&str, &str); 14] = [
    ("image/webp", "webp"),
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/gif", "gif"),
    ("audio/mpeg", "mp3"),
    ("audio/ogg", "ogg"),
    ("audio/wav", "wav"),
    ("audio/webm", "weba"),
    ("audio/mp4", "m4a"),
    ("audio/aac", "aac"),
    ("audio/flac", "flac"),
    ("video/mp4", "mp4"),
    ("video/webm", "webm"),
    ("video/quicktime", "mov"),
];
const OTHER: &str = "bin";

/// One writer at a time, so two saves of the same key can't swap files under each other.
static WRITING: Mutex<()> = Mutex::new(());

/// One stored file, as the page sees it.
#[derive(Serialize, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    /// The file's type ("image/webp"), or "" when unknown.
    pub kind: String,
    pub size: u64,
}

/// A media key the page may use: `img:`, `voc:`, `snd:` or `nte:` (a note's photo or video) followed by
/// letters, digits and `-_:.`.
pub fn valid_key(key: &str) -> bool {
    key.len() <= KEY_MAX
        && ["img:", "voc:", "snd:", "nte:"].iter().any(|p| key.starts_with(p) && key.len() > p.len())
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}

/// "audio/webm;codecs=opus" → the extension to save it with.
fn ext_for(kind: &str) -> &'static str {
    let base = kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    KINDS.iter().find(|(k, _)| *k == base).map(|(_, e)| *e).unwrap_or(OTHER)
}

fn kind_for(ext: &str) -> Option<&'static str> {
    if ext == OTHER {
        return Some("");
    }
    KINDS.iter().find(|(_, e)| *e == ext).map(|(k, _)| *k)
}

fn hex(key: &str) -> String {
    key.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<String> {
    if s.len() % 2 != 0 {
        return None;
    }
    let bytes = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

/// Every file stored for a key (normally one; two only if a save was cut short between steps).
fn files_of(dir: &Path, key: &str) -> Vec<PathBuf> {
    let stem = hex(key);
    let mut out = Vec::new();
    for ext in KINDS.iter().map(|(_, e)| *e).chain(std::iter::once(OTHER)) {
        let p = dir.join(format!("{stem}.{ext}"));
        if p.is_file() {
            out.push(p);
        }
    }
    out
}

/// Save a file under a key, replacing whatever was stored for it. `room` is the free space on the device
/// (None if unknown): the write is refused if it would leave less than RESERVE.
pub fn put(dir: &Path, key: &str, kind: &str, bytes: &[u8], room: Option<u64>) -> Result<(), String> {
    if !valid_key(key) {
        return Err("not a media key".into());
    }
    if bytes.is_empty() {
        return Err("empty file".into());
    }
    if room.is_some_and(|free| free < bytes.len() as u64 + RESERVE) {
        return Err("There isn't enough space on this device for that file.".into());
    }
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stem = hex(key);
    let tmp = dir.join(format!("{stem}.tmp"));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(bytes).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    let target = dir.join(format!("{stem}.{}", ext_for(kind)));
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    for old in files_of(dir, key) {
        if old != target {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(())
}

/// The bytes stored under a key.
pub fn get(dir: &Path, key: &str) -> Result<Vec<u8>, String> {
    if !valid_key(key) {
        return Err("not a media key".into());
    }
    let paths = files_of(dir, key);
    let path = paths
        .into_iter()
        .filter_map(|p| std::fs::metadata(&p).ok().and_then(|m| m.modified().ok().map(|t| (t, p))))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
        .ok_or("not found")?;
    std::fs::read(path).map_err(|e| e.to_string())
}

/// Delete whatever is stored under a key. Deleting something that isn't there is fine.
pub fn del(dir: &Path, key: &str) -> Result<(), String> {
    if !valid_key(key) {
        return Err("not a media key".into());
    }
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    for p in files_of(dir, key) {
        std::fs::remove_file(p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Everything stored, with types and sizes. Leftover temporary files from a cut-off save are cleared.
pub fn list(dir: &Path) -> Result<Vec<Entry>, String> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for item in rd.flatten() {
        let path = item.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Some((stem, ext)) = name.rsplit_once('.') else { continue };
        if ext == "tmp" {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let (Some(key), Some(kind)) = (unhex(stem), kind_for(ext)) else { continue };
        if !valid_key(&key) || out.iter().any(|e: &Entry| e.key == key) {
            continue;
        }
        let size = item.metadata().map(|m| m.len()).unwrap_or(0);
        out.push(Entry { key, kind: kind.into(), size });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(out)
}

/// Everything stored, each with a SHA-256 of its bytes (hex) and when it last changed (ms). Used by sync to
/// work out which pictures and sounds the other device is missing.
pub fn list_detailed(dir: &Path) -> Result<Vec<(Entry, String, u64)>, String> {
    use sha2::{Digest, Sha256};
    let mut out = Vec::new();
    for e in list(dir)? {
        let Some(path) = files_of(dir, &e.key).into_iter().next() else { continue };
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        let changed = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        out.push((e, hash, changed));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fuwa-mine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn keys() {
        assert!(valid_key("img:u-ab12cd:open"));
        assert!(valid_key("snd:u-x"));
        assert!(!valid_key("img:"));
        assert!(!valid_key("pic:u-ab"));
        assert!(!valid_key("img:../../state.json"));
        assert!(!valid_key("img:a/b"));
        assert!(!valid_key("img:a\\b"));
        assert!(!valid_key(&format!("img:{}", "a".repeat(200))));
    }

    #[test]
    fn saves_lists_reads_and_deletes() {
        let dir = temp("rw");
        assert_eq!(list(&dir).unwrap(), vec![]);
        put(&dir, "img:u-a:open", "image/webp", b"pic", None).unwrap();
        put(&dir, "voc:u-a:hello", "audio/webm;codecs=opus", b"voice!", None).unwrap();
        put(&dir, "snd:u-b", "application/x-mystery", b"s", None).unwrap();
        let all = list(&dir).unwrap();
        assert_eq!(
            all,
            vec![
                Entry { key: "img:u-a:open".into(), kind: "image/webp".into(), size: 3 },
                Entry { key: "snd:u-b".into(), kind: "".into(), size: 1 },
                Entry { key: "voc:u-a:hello".into(), kind: "audio/webm".into(), size: 6 },
            ]
        );
        assert_eq!(get(&dir, "voc:u-a:hello").unwrap(), b"voice!");
        del(&dir, "voc:u-a:hello").unwrap();
        del(&dir, "voc:u-a:hello").unwrap();
        assert!(get(&dir, "voc:u-a:hello").is_err());
        assert_eq!(list(&dir).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_type_replaces_the_old_file() {
        let dir = temp("swap");
        put(&dir, "img:u-a:open", "image/webp", b"old", None).unwrap();
        put(&dir, "img:u-a:open", "image/png", b"newer", None).unwrap();
        let all = list(&dir).unwrap();
        assert_eq!(all, vec![Entry { key: "img:u-a:open".into(), kind: "image/png".into(), size: 5 }]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn get_reads_the_newest_extension_when_two_remain() {
        use std::time::Duration;
        let dir = temp("twoext");
        let stem = hex("img:u-a:open");
        put(&dir, "img:u-a:open", "image/webp", b"old", None).unwrap();
        put(&dir, "img:u-a:open", "image/png", b"newer", None).unwrap();
        let png_path = dir.join(format!("{stem}.png"));
        let webp_path = dir.join(format!("{stem}.webp"));
        let png_time = std::fs::metadata(&png_path).unwrap().modified().unwrap();
        std::fs::write(&webp_path, b"old").unwrap();
        std::fs::File::open(&webp_path)
            .unwrap()
            .set_modified(png_time - Duration::from_secs(60))
            .unwrap();
        assert_eq!(get(&dir, "img:u-a:open").unwrap(), b"newer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_bad_keys_empty_files_and_a_full_device() {
        let dir = temp("refuse");
        assert!(put(&dir, "../x", "image/png", b"x", None).is_err());
        assert!(put(&dir, "img:u-a:open", "image/png", b"", None).is_err());
        assert!(put(&dir, "img:u-a:open", "image/png", b"x", Some(RESERVE)).is_err());
        assert!(put(&dir, "img:u-a:open", "image/png", b"x", Some(RESERVE + 10)).is_ok());
        assert!(get(&dir, "img:../../etc").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_strangers_and_clears_leftovers() {
        let dir = temp("strange");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join(format!("{}.tmp", hex("img:u-a:open"))), b"half").unwrap();
        std::fs::write(dir.join(format!("{}.exe", hex("img:u-a:open"))), b"x").unwrap();
        std::fs::write(dir.join(format!("{}.png", hex("../../evil"))), b"x").unwrap();
        assert_eq!(list(&dir).unwrap(), vec![]);
        assert!(!dir.join(format!("{}.tmp", hex("img:u-a:open"))).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
