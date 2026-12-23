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

fn usable_json(text: &str) -> bool {
    if serde_json::from_str::<serde_json::Value>(text).is_ok() {
        return true;
    }
    json_like_js(text)
}

const JSON_PARSE_DEPTH_MAX: u32 = 512;

fn json_like_js(text: &str) -> bool {
    let mut p = JsonWalk::new(text.trim());
    if !p.value() {
        return false;
    }
    p.ws();
    p.i >= p.s.len()
}

struct JsonWalk<'a> {
    s: &'a str,
    i: usize,
    depth: u32,
}

impl<'a> JsonWalk<'a> {
    fn new(s: &'a str) -> Self {
        Self { s, i: 0, depth: 0 }
    }

    fn ws(&mut self) {
        while let Some(c) = self.s[self.i..].chars().next() {
            if c.is_ascii_whitespace() {
                self.i += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn lit(&mut self, token: &str) -> bool {
        if self.s[self.i..].starts_with(token) {
            self.i += token.len();
            true
        } else {
            false
        }
    }

    fn bump(&mut self, c: char) -> bool {
        if self.s[self.i..].starts_with(c) {
            self.i += c.len_utf8();
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> bool {
        self.ws();
        match self.s[self.i..].chars().next() {
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => self.string(),
            Some('t') => self.lit("true"),
            Some('f') => self.lit("false"),
            Some('n') => self.lit("null"),
            Some('-') | Some('0'..='9') => self.number(),
            _ => false,
        }
    }

    fn nested<F: FnOnce(&mut Self) -> bool>(&mut self, f: F) -> bool {
        if self.depth >= JSON_PARSE_DEPTH_MAX {
            return false;
        }
        self.depth += 1;
        let ok = f(self);
        self.depth -= 1;
        ok
    }

    fn object(&mut self) -> bool {
        self.nested(|p| {
            if !p.bump('{') {
                return false;
            }
            p.ws();
            if p.bump('}') {
                return true;
            }
            loop {
                if !p.string() {
                    return false;
                }
                p.ws();
                if !p.bump(':') {
                    return false;
                }
                if !p.value() {
                    return false;
                }
                p.ws();
                if p.bump('}') {
                    return true;
                }
                if !p.bump(',') {
                    return false;
                }
                p.ws();
            }
        })
    }

    fn array(&mut self) -> bool {
        self.nested(|p| {
            if !p.bump('[') {
                return false;
            }
            p.ws();
            if p.bump(']') {
                return true;
            }
            loop {
                if !p.value() {
                    return false;
                }
                p.ws();
                if p.bump(']') {
                    return true;
                }
                if !p.bump(',') {
                    return false;
                }
                p.ws();
            }
        })
    }

    fn string(&mut self) -> bool {
        if !self.bump('"') {
            return false;
        }
        while self.i < self.s.len() {
            let c = match self.s[self.i..].chars().next() {
                Some(c) => c,
                None => return false,
            };
            if c == '"' {
                self.i += 1;
                return true;
            }
            if c == '\\' {
                self.i += 1;
                if self.i >= self.s.len() {
                    return false;
                }
                let e = self.s[self.i..].chars().next().unwrap();
                match e {
                    '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' => {
                        self.i += 1;
                    }
                    'u' => {
                        self.i += 1;
                        for _ in 0..4 {
                            let h = match self.s[self.i..].chars().next() {
                                Some(c) if c.is_ascii_hexdigit() => c,
                                _ => return false,
                            };
                            self.i += h.len_utf8();
                        }
                    }
                    _ => return false,
                }
                continue;
            }
            if c.is_control() {
                return false;
            }
            self.i += c.len_utf8();
        }
        false
    }

    fn digits(&mut self) -> bool {
        if !self
            .s
            .get(self.i..)
            .and_then(|t| t.chars().next())
            .is_some_and(|d| d.is_ascii_digit())
        {
            return false;
        }
        while self
            .s
            .get(self.i..)
            .and_then(|t| t.chars().next())
            .is_some_and(|d| d.is_ascii_digit())
        {
            self.i += 1;
        }
        true
    }

    fn number(&mut self) -> bool {
        if self.bump('-') {
            // optional leading minus
        }
        let c = match self.s[self.i..].chars().next() {
            Some(c) => c,
            None => return false,
        };
        if c == '0' {
            self.i += 1;
        } else if c.is_ascii_digit() {
            self.i += c.len_utf8();
            while self
                .s
                .get(self.i..)
                .and_then(|t| t.chars().next())
                .is_some_and(|d| d.is_ascii_digit())
            {
                self.i += 1;
            }
        } else {
            return false;
        }
        if self.bump('.') {
            if !self.digits() {
                return false;
            }
        }
        let here = self.i;
        if self.lit("e") || self.lit("E") {
            let _ = self.bump('+') || self.bump('-');
            if !self.digits() {
                return false;
            }
        } else {
            self.i = here;
        }
        true
    }
}

fn nonempty(dir: &Path, name: &str) -> bool {
    std::fs::metadata(dir.join(name)).is_ok_and(|m| m.len() > 0)
}

fn read_raw(dir: &Path, name: &str) -> Result<Option<String>, String> {
    match std::fs::read(dir.join(name)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
        Ok(bytes) if bytes.len() > MAX_BYTES => Ok(None),
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Ok(Some(text)),
            Err(_) => Ok(None),
        },
    }
}

fn read_tmp_soft(dir: &Path) -> Option<String> {
    read_raw(dir, TMP).ok().flatten()
}

/// The saved data, or None on a first start (nothing saved yet). Falls back to the previous copy if the
/// current one is missing, empty, or not valid JSON (for example a save cut short mid-write).
pub fn read(dir: &Path) -> Result<Option<String>, String> {
    let _one_at_a_time = WRITING.lock().unwrap_or_else(|e| e.into_inner());

    if let Some(text) = read_raw(dir, NOW)? {
        if !text.trim().is_empty() && usable_json(&text) {
            return Ok(Some(text));
        }
    }

    if let Some(text) = read_tmp_soft(dir) {
        if !text.trim().is_empty() && usable_json(&text) {
            return Ok(Some(text));
        }
    }

    if let Some(text) = read_raw(dir, PREV)? {
        if !text.trim().is_empty() && usable_json(&text) {
            return Ok(Some(text));
        }
    }

    if nonempty(dir, NOW) || nonempty(dir, PREV) || nonempty(dir, TMP) {
        return Err("saved data could not be read".into());
    }
    Ok(None)
}

fn now_is_good(dir: &Path) -> bool {
    match read_raw(dir, NOW) {
        Ok(Some(text)) => !text.trim().is_empty() && usable_json(&text),
        _ => false,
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
        f.sync_all().map_err(|e| e.to_string())?;
    }
    let now = dir.join(NOW);
    let prev = dir.join(PREV);
    let mut moved_now_aside = false;
    if now_is_good(dir) {
        std::fs::rename(&now, &prev).map_err(|e| e.to_string())?;
        moved_now_aside = true;
    }
    if let Err(e) = std::fs::rename(&tmp, &now) {
        if moved_now_aside && !now.exists() && prev.exists() {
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
    fn corrupt_current_json_falls_back_to_the_previous_copy() {
        let dir = temp("bad-json");
        write(&dir, "{\"a\":1}").unwrap();
        write(&dir, "{\"a\":2}").unwrap();
        std::fs::write(dir.join(NOW), "{\"a\":").unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("{\"a\":1}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_tmp_is_ignored_when_the_current_copy_is_missing() {
        let dir = temp("bad-tmp");
        write(&dir, "{\"a\":1}").unwrap();
        write(&dir, "{\"a\":2}").unwrap();
        std::fs::remove_file(dir.join(NOW)).unwrap();
        std::fs::write(dir.join(TMP), [0xff, 0xfe]).unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("{\"a\":1}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_with_a_corrupt_current_does_not_replace_prev() {
        let dir = temp("keep-prev");
        write(&dir, "{\"a\":1}").unwrap();
        write(&dir, "{\"a\":2}").unwrap();
        std::fs::write(dir.join(NOW), "not json").unwrap();
        write(&dir, "{\"a\":3}").unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("{\"a\":3}"));
        assert_eq!(std::fs::read_to_string(dir.join(PREV)).unwrap(), "{\"a\":1}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_like_js_matches_json_parse_surrogates_not_garbage() {
        assert!(json_like_js(r#"{"x":"\uD800"}"#));
        assert!(!json_like_js("t rue"));
        assert!(!json_like_js("1 .5"));
        assert!(!json_like_js(r#""\x41""#));
        let ok_depth = "[".repeat(512) + &"]".repeat(512);
        assert!(json_like_js(&ok_depth));
        let deep = "[".repeat(513) + &"]".repeat(513);
        assert!(!json_like_js(&deep));
    }

    #[test]
    fn lone_surrogate_escape_json_is_kept_as_the_current_copy() {
        let dir = temp("surrogate");
        let body = r#"{"x":"\uD800"}"#;
        write(&dir, body).unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some(body));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_utf8_on_the_current_copy_falls_back_to_prev() {
        let dir = temp("utf8-now");
        write(&dir, "{\"a\":1}").unwrap();
        write(&dir, "{\"a\":2}").unwrap();
        std::fs::write(dir.join(NOW), [0xff, 0xfe, b'{']).unwrap();
        assert_eq!(read(&dir).unwrap().as_deref(), Some("{\"a\":1}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_copies_return_an_error_not_a_fresh_start() {
        let dir = temp("all-bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(NOW), "{\"x\":").unwrap();
        std::fs::write(dir.join(PREV), "also bad").unwrap();
        assert!(read(&dir).is_err());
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