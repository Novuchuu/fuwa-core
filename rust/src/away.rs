//! An optional encrypted file in a folder the person picks. Off until they turn it on.
//!
//! The file is ciphertext. The key stays on this device and is shared only inside an already
//! encrypted sync with a paired device. Fuwa does not upload the file and does not choose the folder.
//! A lost device that never receives the new key cannot read a file written after the key moved on.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAGIC: &[u8] = b"FUWA1";
const MAX_PLAIN: usize = 8 * 1024 * 1024;

pub fn enabled(dir: &Path) -> bool {
    folder(dir).is_some()
}

pub fn folder(dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dir.join("away.path")).ok()?;
    let path = PathBuf::from(text.trim());
    if path.as_os_str().is_empty() || !path.is_absolute() || !path.is_dir() {
        return None;
    }
    Some(path)
}

/// Turn the folder on, or pass `None` to turn it off. Off deletes the path, not the key, so turning
/// it back on does not fork a second key. Nothing is written into the folder until a sync publishes.
pub fn set_folder(dir: &Path, path: Option<&str>) -> Result<(), String> {
    let file = dir.join("away.path");
    let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        let _ = std::fs::remove_file(file);
        return Ok(());
    };
    let chosen = PathBuf::from(path);
    if !chosen.is_absolute() {
        return Err("Choose a folder on this device.".into());
    }
    if !chosen.is_dir() {
        return Err("That folder isn't there.".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(&file, path).map_err(|e| e.to_string())?;
    let _ = ensure_key(dir)?;
    Ok(())
}

fn key_path(dir: &Path) -> PathBuf {
    dir.join("away.key")
}

fn ensure_key(dir: &Path) -> Result<[u8; 32], String> {
    if let Some(k) = read_key(dir) {
        return Ok(k);
    }
    let mut k = [0u8; 32];
    getrandom::getrandom(&mut k).map_err(|e| e.to_string())?;
    write_key(dir, &k)?;
    Ok(k)
}

fn read_key(dir: &Path) -> Option<[u8; 32]> {
    let b = std::fs::read(key_path(dir)).ok()?;
    if b.len() != 32 {
        return None;
    }
    let mut k = [0u8; 32];
    k.copy_from_slice(&b);
    Some(k)
}

fn write_key(dir: &Path, key: &[u8; 32]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = key_path(dir);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path).map_err(|e| e.to_string())?;
        f.write_all(key).map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, key).map_err(|e| e.to_string())
    }
}

pub fn key_hex(dir: &Path) -> Option<String> {
    read_key(dir).map(hex)
}

fn hex(k: [u8; 32]) -> String {
    k.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut k = [0u8; 32];
    for i in 0..32 {
        k[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(k)
}

/// The key of the device with the greater id. After every pair has exchanged, all four agree.
pub fn agree(my_id: &str, my_key: &[u8; 32], their_id: &str, their_key: &[u8; 32]) -> [u8; 32] {
    if their_id > my_id { *their_key } else { *my_key }
}

/// Learn a paired device's key. Ignored while this device has the folder turned off.
pub fn take_peer_key(dir: &Path, my_id: &str, their_id: &str, their_hex: &str) -> Result<(), String> {
    if !enabled(dir) {
        return Ok(());
    }
    let Some(their) = unhex(their_hex) else { return Ok(()) };
    let mine = ensure_key(dir)?;
    let next = agree(my_id, &mine, their_id, &their);
    if next != mine {
        write_key(dir, &next)?;
    }
    Ok(())
}

pub fn note_key(dir: &Path, my_id: &str, their_id: &str, head: &Value) {
    if let Some(k) = head.get("away").and_then(Value::as_str) {
        let _ = take_peer_key(dir, my_id, their_id, k);
    }
}

/// Add this device's key to a hello, only while the folder is on. Older devices ignore the field.
pub fn attach(dir: &Path, mut head: Value) -> Value {
    if enabled(dir) {
        if let Some(k) = key_hex(dir) {
            if let Some(o) = head.as_object_mut() {
                o.insert("away".into(), Value::String(k));
            }
        }
    }
    head
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn seal(key: &[u8; 32], plain: &[u8]) -> Result<Vec<u8>, String> {
    if plain.len() > MAX_PLAIN {
        return Err("That document is too large for the folder.".into());
    }
    let mut nonce_b = [0u8; 12];
    getrandom::getrandom(&mut nonce_b).map_err(|e| e.to_string())?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let ct = cipher.encrypt(Nonce::from_slice(&nonce_b), plain).map_err(|_| "Couldn't seal the file.".to_string())?;
    let mut out = Vec::with_capacity(MAGIC.len() + nonce_b.len() + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce_b);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn open_sealed(key: &[u8; 32], bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < MAGIC.len() + 12 + 16 || &bytes[..MAGIC.len()] != MAGIC {
        return Err("That file isn't a Fuwa sync.".into());
    }
    let nonce = &bytes[MAGIC.len()..MAGIC.len() + 12];
    let ct = &bytes[MAGIC.len() + 12..];
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    cipher.decrypt(Nonce::from_slice(nonce), ct).map_err(|_| "Couldn't read that file.".to_string())
}

/// Write this device's document as ciphertext. Does nothing useful while the folder is off.
pub fn publish(dir: &Path, my_id: &str, plain: &[u8]) -> Result<(), String> {
    let Some(folder) = folder(dir) else { return Err("Away from home is off.".into()) };
    if !safe_id(my_id) {
        return Err("bad device".into());
    }
    let key = ensure_key(dir)?;
    let sealed = seal(&key, plain)?;
    let dest = folder.join(format!("fuwa-{my_id}.bin"));
    let tmp = folder.join(format!("fuwa-{my_id}.bin.tmp"));
    std::fs::write(&tmp, &sealed).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(())
}

/// The other devices' documents. A file that does not open with this key is skipped.
pub fn collect(dir: &Path, my_id: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let Some(folder) = folder(dir) else { return Ok(Vec::new()) };
    let Some(key) = read_key(dir) else { return Ok(Vec::new()) };
    let rd = std::fs::read_dir(&folder).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_prefix("fuwa-").and_then(|s| s.strip_suffix(".bin")) else { continue };
        if id == my_id || !safe_id(id) {
            continue;
        }
        let bytes = std::fs::read(item.path()).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_PLAIN + 64 {
            continue;
        }
        if let Ok(plain) = open_sealed(&key, &bytes) {
            out.push((id.to_string(), plain));
        }
        if out.len() == 8 {
            break;
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fuwa-away-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn it_stays_off_and_a_public_style_path_is_not_required() {
        let dir = tmp("off");
        assert!(!enabled(&dir));
        assert!(publish(&dir, "aa", b"secret").is_err());
        assert!(collect(&dir, "aa").unwrap().is_empty());
        let folder = tmp("folder");
        set_folder(&dir, Some(folder.to_str().unwrap())).unwrap();
        assert!(enabled(&dir));
        set_folder(&dir, None).unwrap();
        assert!(!enabled(&dir));
        assert!(std::fs::read_dir(&folder).unwrap().next().is_none());
    }

    #[test]
    fn four_devices_agree_on_one_key_and_the_folder_holds_only_ciphertext() {
        let folder = tmp("shared-folder");
        let ids = ["aaaa", "bbbb", "cccc", "dddd"];
        let dirs: Vec<PathBuf> = ids.iter().map(|id| tmp(&format!("dev-{id}"))).collect();
        for d in &dirs {
            set_folder(d, Some(folder.to_str().unwrap())).unwrap();
        }
        // A full exchange. The greatest id's key wins.
        for i in 0..ids.len() {
            for j in 0..ids.len() {
                if i == j {
                    continue;
                }
                let their = key_hex(&dirs[j]).unwrap();
                take_peer_key(&dirs[i], ids[i], ids[j], &their).unwrap();
            }
        }
        let key = read_key(&dirs[0]).unwrap();
        for d in &dirs {
            assert_eq!(read_key(d).unwrap(), key);
        }
        let plains = [b"title from a".as_slice(), b"title from b", b"title from c", b"title from d"];
        for (d, (id, plain)) in dirs.iter().zip(ids.iter().zip(plains)) {
            publish(d, id, plain).unwrap();
        }
        for (i, d) in dirs.iter().enumerate() {
            let got = collect(d, ids[i]).unwrap();
            assert_eq!(got.len(), 3);
            for (id, plain) in got {
                let want = plains[ids.iter().position(|x| x == &id).unwrap()];
                assert_eq!(plain, want);
            }
        }
        for id in ids {
            let bytes = std::fs::read(folder.join(format!("fuwa-{id}.bin"))).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("title from"));
            assert!(bytes.starts_with(MAGIC));
        }
        let mut wrong = key;
        wrong[0] ^= 0xff;
        let sample = std::fs::read(folder.join("fuwa-aaaa.bin")).unwrap();
        assert!(open_sealed(&wrong, &sample).is_err());
    }
}
