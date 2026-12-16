//! An optional encrypted file in a folder the person picks. Off until they turn it on.
//!
//! The file is ciphertext. The key stays on this device and is shared inside encrypted sync with a paired
//! device, or through a passphrase-protected export. Fuwa does not upload the file and does not choose the folder.

mod io;
mod key_share;
mod migrate;
mod store;

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use key_share::{unwrap_key, wrap_key};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub use store::{set_snapshot_keep, snapshot_keep};

const MAGIC: &[u8] = b"FUWA1";
const MAX_PLAIN: usize = 8 * 1024 * 1024;

pub fn app_subdir_name() -> &'static str {
    store::app_subdir(crate::app().slug)
}

pub fn enabled(dir: &Path) -> bool {
    store::target(dir).is_some()
}

pub fn folder(dir: &Path) -> Option<PathBuf> {
    match store::root_target(dir)? {
        store::Target::Path(p) => Some(p),
        store::Target::Uri { .. } => None,
    }
}

pub fn folder_label(dir: &Path) -> String {
    store::display_label(dir)
}

/// Turn the folder on, or pass `None` to turn it off. Path may be a filesystem path or a `content://` tree URI.
pub fn set_folder(dir: &Path, path: Option<&str>) -> Result<(), String> {
    let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        store::clear(dir)?;
        return Ok(());
    };
    if path.starts_with("content://") {
        store::set_uri(dir, path)?;
    } else {
        store::set_path(dir, path)?;
    }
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
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| e.to_string())?;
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

pub fn export_key_code(dir: &Path, passphrase: &str) -> Result<String, String> {
    let key = read_key(dir).ok_or("Turn on the away folder first.")?;
    wrap_key(&key, passphrase)
}

pub fn import_key_code(dir: &Path, passphrase: &str, blob: &str) -> Result<(), String> {
    let key = unwrap_key(blob, passphrase)?;
    write_key(dir, &key)?;
    Ok(())
}

pub fn key_export_qr(blob: &str) -> Result<String, String> {
    let svg = qrcode::QrCode::new(blob.as_bytes())
        .map_err(|_| "Couldn't make a QR code.".to_string())?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(qrcode::render::svg::Color("#2c2b36"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build();
    Ok(svg)
}

/// The key of the device with the greater id. After every pair has exchanged, all four agree.
pub fn agree(my_id: &str, my_key: &[u8; 32], their_id: &str, their_key: &[u8; 32]) -> [u8; 32] {
    if their_id > my_id {
        *their_key
    } else {
        *my_key
    }
}

pub fn take_peer_key(dir: &Path, my_id: &str, their_id: &str, their_hex: &str) -> Result<(), String> {
    if !enabled(dir) {
        return Ok(());
    }
    let Some(their) = unhex(their_hex) else {
        return Ok(());
    };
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
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_b), plain)
        .map_err(|_| "Couldn't seal the file.".to_string())?;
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
    cipher
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| "Couldn't read that file.".to_string())
}

/// Write this device's sealed document to the folder. Same as [`publish`]; the name marks the "always publish mine" entry point.
pub fn publish_mine(dir: &Path, my_id: &str, plain: &[u8]) -> Result<(), String> {
    nonfatal(|| publish(dir, my_id, plain))
}

/// A panic inside away-folder work becomes an error, so the folder can never take the app down.
fn nonfatal<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err("The away folder couldn't be used.".into()),
    }
}

fn read_key_for_migrate(dir: &Path) -> Option<[u8; 32]> {
    read_key(dir)
}

fn opens_with_key(key: &[u8; 32], bytes: &[u8]) -> bool {
    open_sealed(key, bytes).is_ok()
}

pub fn publish(dir: &Path, my_id: &str, plain: &[u8]) -> Result<(), String> {
    let Some(target) = store::workspace(dir) else {
        return Err("Away from home is off.".into());
    };
    if !safe_id(my_id) {
        return Err("bad device".into());
    }
    let key = ensure_key(dir)?;
    let sealed = seal(&key, plain)?;
    let name = format!("fuwa-{my_id}.bin");
    io::write_atomic(&target, &name, &sealed)?;
    maybe_snapshot(dir, &target, my_id, &sealed)?;
    Ok(())
}

fn maybe_snapshot(dir: &Path, target: &store::Target, my_id: &str, sealed: &[u8]) -> Result<(), String> {
    let keep = snapshot_keep(dir);
    if keep == 0 {
        return Ok(());
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let snap_name = format!("fuwa-{my_id}-snap-{ts}.bin");
    let _ = io::write_atomic(target, &snap_name, sealed);
    let mut snaps: Vec<String> = io::list_bins(target)?
        .into_iter()
        .filter_map(|id| {
            id.strip_prefix(&format!("{my_id}-snap-"))
                .filter(|s| s.chars().all(|c| c.is_ascii_digit()))
                .map(|s| s.to_string())
        })
        .collect();
    snaps.sort();
    while snaps.len() > keep {
        let old = snaps.remove(0);
        let _ = io::delete_file(target, &format!("fuwa-{my_id}-snap-{old}.bin"));
    }
    Ok(())
}

/// The other devices' documents. A file that does not open with this key is skipped. Missing or slow folders are skipped quietly.
pub fn collect(dir: &Path, my_id: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    nonfatal(|| collect_inner(dir, my_id))
}

fn collect_inner(dir: &Path, my_id: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let Some(target) = store::workspace(dir) else {
        return Ok(Vec::new());
    };
    let Some(key) = read_key(dir) else {
        return Ok(Vec::new());
    };
    let names = match io::list_bins(&target) {
        Ok(n) => n,
        Err(_) => return Ok(Vec::new()),
    };
    let mut out = Vec::new();
    for id in names {
        if id == my_id || !safe_id(&id) {
            continue;
        }
        let Ok(bytes) = io::read_file(&target, &format!("fuwa-{id}.bin")) else {
            continue;
        };
        if bytes.len() > MAX_PLAIN + 64 {
            continue;
        }
        if let Ok(plain) = open_sealed(&key, &bytes) {
            out.push((id, plain));
        }
        if out.len() == 8 {
            break;
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// `fuwa-*.bin` files from other devices that look sealed but do not open with this key.
pub fn foreign_locked_count(dir: &Path, my_id: &str) -> usize {
    nonfatal(|| Ok(foreign_locked_count_inner(dir, my_id))).unwrap_or(0)
}

fn foreign_locked_count_inner(dir: &Path, my_id: &str) -> usize {
    let Some(target) = store::workspace(dir) else {
        return 0;
    };
    let Some(key) = read_key(dir) else {
        return 0;
    };
    let Ok(names) = io::list_bins(&target) else {
        return 0;
    };
    names
        .into_iter()
        .filter(|id| *id != my_id && safe_id(id))
        .filter(|id| {
            let Ok(bytes) = io::read_file(&target, &format!("fuwa-{id}.bin")) else {
                return false;
            };
            if bytes.len() < MAGIC.len() + 12 + 16 || &bytes[..MAGIC.len()] != MAGIC {
                return false;
            }
            open_sealed(&key, &bytes).is_err()
        })
        .count()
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
    fn missing_folder_skips_collect_quietly() {
        let dir = tmp("gone");
        let folder = tmp("mount");
        set_folder(&dir, Some(folder.to_str().unwrap())).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(collect(&dir, "aa").unwrap().is_empty());
    }

    #[test]
    fn four_devices_agree_on_one_key_and_the_folder_holds_only_ciphertext() {
        let folder = tmp("shared-folder");
        let ids = ["aaaa", "bbbb", "cccc", "dddd"];
        let dirs: Vec<PathBuf> = ids.iter().map(|id| tmp(&format!("dev-{id}"))).collect();
        for d in &dirs {
            set_folder(d, Some(folder.to_str().unwrap())).unwrap();
        }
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
        let plains = [
            b"title from a".as_slice(),
            b"title from b",
            b"title from c",
            b"title from d",
        ];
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
        let app = store::app_subdir(crate::app().slug);
        for id in ids {
            let bytes = std::fs::read(folder.join(app).join(format!("fuwa-{id}.bin"))).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("title from"));
            assert!(bytes.starts_with(MAGIC));
        }
        let mut wrong = key;
        wrong[0] ^= 0xff;
        let sample = std::fs::read(folder.join(app).join("fuwa-aaaa.bin")).unwrap();
        assert!(open_sealed(&wrong, &sample).is_err());
    }

    #[test]
    fn an_empty_folder_gets_this_devices_file_after_publish_mine() {
        let dir = tmp("pub");
        let folder = tmp("pub-folder");
        set_folder(&dir, Some(folder.to_str().unwrap())).unwrap();
        let id = "aabbccddeeff0011";
        assert!(publish_mine(&dir, id, b"hello").is_ok());
        let path = folder.join(store::app_subdir(crate::app().slug)).join(format!("fuwa-{id}.bin"));
        assert!(path.is_file());
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.starts_with(MAGIC));
        assert!(collect(&dir, id).unwrap().is_empty());
    }

    #[test]
    fn two_devices_converge_through_the_folder_with_no_lan() {
        let folder = tmp("conv-folder");
        let a_dir = tmp("conv-a");
        let b_dir = tmp("conv-b");
        set_folder(&a_dir, Some(folder.to_str().unwrap())).unwrap();
        set_folder(&b_dir, Some(folder.to_str().unwrap())).unwrap();
        let blob = export_key_code(&a_dir, "match-keys").unwrap();
        import_key_code(&b_dir, "match-keys", &blob).unwrap();
        let id_a = "1111111111111111";
        let id_b = "2222222222222222";
        publish_mine(&a_dir, id_a, br#"{"v":1}"#).unwrap();
        for part in collect(&b_dir, id_b).unwrap() {
            assert_eq!(part.0, id_a);
        }
        publish_mine(&b_dir, id_b, br#"{"v":2}"#).unwrap();
        let got_a = collect(&a_dir, id_a).unwrap();
        assert_eq!(got_a.len(), 1);
        assert_eq!(got_a[0].1, br#"{"v":2}"#);
        publish_mine(&a_dir, id_a, br#"{"v":3}"#).unwrap();
        let got_b = collect(&b_dir, id_b).unwrap();
        assert_eq!(got_b[0].1, br#"{"v":3}"#);
    }

    #[test]
    fn foreign_locked_count_skips_unreadable_peer_files() {
        let folder = tmp("foreign-folder");
        let mine_dir = tmp("foreign-mine");
        let theirs_dir = tmp("foreign-theirs");
        set_folder(&mine_dir, Some(folder.to_str().unwrap())).unwrap();
        set_folder(&theirs_dir, Some(folder.to_str().unwrap())).unwrap();
        let id_m = "aaaaaaaaaaaaaaaa";
        let id_t = "bbbbbbbbbbbbbbbb";
        publish_mine(&mine_dir, id_m, b"mine").unwrap();
        publish_mine(&theirs_dir, id_t, b"theirs").unwrap();
        assert_eq!(foreign_locked_count(&mine_dir, id_m), 1);
        let blob = export_key_code(&theirs_dir, "tea-time").unwrap();
        import_key_code(&mine_dir, "tea-time", &blob).unwrap();
        assert_eq!(foreign_locked_count(&mine_dir, id_m), 0);
        assert_eq!(collect(&mine_dir, id_m).unwrap().len(), 1);
    }

    #[test]
    fn two_apps_share_one_fuwa_root_in_separate_subfolders() {
        use crate::away::migrate::app_path_for_slug;
        let root = tmp("fuwa-root");
        let focus_sync = tmp("sync-focus");
        let plan_sync = tmp("sync-plan");
        set_folder(&focus_sync, Some(root.to_str().unwrap())).unwrap();
        set_folder(&plan_sync, Some(root.to_str().unwrap())).unwrap();
        let focus_ws = app_path_for_slug(&root, "fuwa-focus");
        let plan_ws = app_path_for_slug(&root, "fuwa-plan");
        std::fs::create_dir_all(&focus_ws).unwrap();
        std::fs::create_dir_all(&plan_ws).unwrap();
        let id_f = "aaaaaaaaaaaaaaaa";
        let id_p = "bbbbbbbbbbbbbbbb";
        let focus_target = store::Target::Path(focus_ws.clone());
        let plan_target = store::Target::Path(plan_ws.clone());
        let key = read_key(&focus_sync).unwrap();
        write_key(&plan_sync, &key).unwrap();
        let sealed = seal(&key, b"focus-only").unwrap();
        io::write_atomic(&focus_target, &format!("fuwa-{id_f}.bin"), &sealed).unwrap();
        let sealed_p = seal(&key, b"plan-only").unwrap();
        io::write_atomic(&plan_target, &format!("fuwa-{id_p}.bin"), &sealed_p).unwrap();
        assert!(focus_ws.join(format!("fuwa-{id_f}.bin")).is_file());
        assert!(plan_ws.join(format!("fuwa-{id_p}.bin")).is_file());
        assert!(!root.join(format!("fuwa-{id_f}.bin")).exists());
        assert!(io::list_bins(&focus_target).unwrap().contains(&id_f.to_string()));
        assert!(!io::list_bins(&focus_target).unwrap().contains(&id_p.to_string()));
    }

    #[test]
    fn legacy_root_bins_move_into_this_apps_subfolder_when_the_key_fits() {
        let root = tmp("legacy-root");
        let sync_dir = tmp("legacy-sync");
        set_folder(&sync_dir, Some(root.to_str().unwrap())).unwrap();
        let id = "cccccccccccccccc";
        let key = read_key(&sync_dir).unwrap();
        let sealed = seal(&key, b"old-spot").unwrap();
        std::fs::write(root.join(format!("fuwa-{id}.bin")), sealed).unwrap();
        let ws = store::workspace(&sync_dir).unwrap();
        let store::Target::Path(app_path) = ws else {
            panic!("path workspace");
        };
        assert!(app_path.join(format!("fuwa-{id}.bin")).is_file());
        assert!(!root.join(format!("fuwa-{id}.bin")).exists());
    }

    #[test]
    fn passphrase_export_import_round_trip() {
        let dir = tmp("wrap");
        let folder = tmp("f");
        set_folder(&dir, Some(folder.to_str().unwrap())).unwrap();
        let blob = export_key_code(&dir, "tea-time").unwrap();
        let other = tmp("other");
        import_key_code(&other, "tea-time", &blob).unwrap();
        assert_eq!(read_key(&dir).unwrap(), read_key(&other).unwrap());
    }
}