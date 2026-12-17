//! One pairing for every Fuwa app on this computer, a lost-device revoke, and a new-phone bundle.
//!
//! Each app still keeps its own data and its own port. The key and the list of trusted devices can be
//! shared, so pairing the phone in one app is enough for the others. An app that already has its own key
//! keeps it, so devices it is already paired with are not stranded.
//!
//! Nothing here leaves the computer. There is no account and no server.

use crate::p2p::{self, Peer};
use std::path::{Path, PathBuf};

fn shared_pairing(root: &Path) -> PathBuf {
    root.join("pairing")
}

/// Use the shared key when this app has none yet. An app that already has a key keeps it.
/// The first app to create a key publishes it, so a later app on this computer is the same device.
pub fn adopt_keys(app_dir: &Path, shared_root: &Path) -> Result<p2p::Keys, String> {
    let shared = shared_pairing(shared_root);
    let app_key = app_dir.join("identity.key");
    let shared_key = shared.join("identity.key");
    if app_key.is_file() {
        let keys = p2p::keys(app_dir)?;
        if !shared_key.is_file() {
            copy_file(&app_key, &shared_key)?;
        }
        return Ok(keys);
    }
    if shared_key.is_file() {
        std::fs::create_dir_all(app_dir).map_err(|e| e.to_string())?;
        copy_file(&shared_key, &app_key)?;
        return p2p::keys(app_dir);
    }
    let keys = p2p::keys(app_dir)?;
    copy_file(&app_key, &shared_key)?;
    Ok(keys)
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::copy(from, to).map_err(|e| e.to_string())?;
    Ok(())
}

/// Copy trusted devices both ways. A device this app has revoked is not brought back.
pub fn share_peers(app_dir: &Path, shared_root: &Path) -> Result<(), String> {
    let shared = shared_pairing(shared_root);
    std::fs::create_dir_all(&shared).map_err(|e| e.to_string())?;
    let mut mine = p2p::peers(app_dir);
    let mut theirs = p2p::peers(&shared);
    let gone = p2p::gone(app_dir);
    theirs.retain(|p| !p2p::is_revoked(app_dir, &p.id) && !gone.iter().any(|g| g.id == p.id && g.at >= p.since));
    for p in theirs {
        if !mine.iter().any(|m| m.id == p.id) && !p2p::is_revoked(app_dir, &p.id) {
            // Trust follows the device, but each app listens on its own port and syncs independently.
            mine.push(Peer {
                id: p.id,
                name: p.name,
                key: p.key,
                host: p.host,
                port: crate::app().tcp_port,
                kind: p.kind,
                since: p.since,
                via: p.via,
                ..Peer::default()
            });
        }
    }
    for p in &mine {
        if !p2p::peers(&shared).iter().any(|s| s.id == p.id) {
            p2p::remember(&shared, p.clone())?;
        }
    }
    for p in mine {
        if !p2p::peers(app_dir).iter().any(|m| m.id == p.id) {
            p2p::remember(app_dir, p)?;
        }
    }
    Ok(())
}

/// Where a new phone can read what each app registered. Only files this computer wrote.
pub fn register_bundle(shared_root: &Path, slug: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    if slug.is_empty() || slug.len() > 40 || !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("bad app name".into());
    }
    let dir = shared_pairing(shared_root).join("bundle");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{slug}.bin"));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{slug}.name")), name).map_err(|e| e.to_string())?;
    Ok(())
}

/// Copy every registered app blob into `into`. Returns the slugs. Used after a new pairing, on this computer only.
pub fn pull_bundle(shared_root: &Path, into: &Path) -> Result<Vec<String>, String> {
    let dir = shared_pairing(shared_root).join("bundle");
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let rd = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut slugs = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let Some(slug) = name.strip_suffix(".bin") else { continue };
        let bytes = std::fs::read(item.path()).map_err(|e| e.to_string())?;
        std::fs::write(into.join(format!("{slug}.bin")), bytes).map_err(|e| e.to_string())?;
        slugs.push(slug.to_string());
    }
    slugs.sort();
    Ok(slugs)
}

const BG_NAME: &str = "background.json";

/// Background sync defaults on when this computer already has paired devices and nobody opted out.
/// The flag stays in the shared folder, not in an app.
pub fn set_background(shared_root: &Path, on: bool) -> Result<(), String> {
    let path = shared_pairing(shared_root).join(BG_NAME);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body: &[u8] = if on { b"{\"on\":true}" } else { b"{\"on\":false}" };
    std::fs::write(&path, body).map_err(|e| e.to_string())
}

fn background_file_state(shared_root: &Path) -> Option<bool> {
    let raw = std::fs::read_to_string(shared_pairing(shared_root).join(BG_NAME)).ok()?;
    if raw.contains("\"on\":false") {
        return Some(false);
    }
    if raw.contains("\"on\":true") {
        return Some(true);
    }
    None
}

/// True when the shared switch is on, or when it was never set and this computer has paired devices.
pub fn background_enabled(shared_root: &Path) -> bool {
    match background_file_state(shared_root) {
        Some(on) => on,
        None => !p2p::peers(&shared_pairing(shared_root)).is_empty(),
    }
}

/// Persists the default when there are paired devices and no explicit choice yet. Respects `{"on":false}`.
pub fn ensure_background_default(shared_root: &Path) -> Result<(), String> {
    if background_file_state(shared_root).is_some() {
        return Ok(());
    }
    if p2p::peers(&shared_pairing(shared_root)).is_empty() {
        return Ok(());
    }
    set_background(shared_root, true)
}

/// The line a Windows startup entry would run. Empty when background sync is off, so nothing is registered.
pub fn windows_startup_line(shared_root: &Path, exe: &Path) -> String {
    if !background_enabled(shared_root) {
        return String::new();
    }
    format!("{} --fuwa-background", exe.display())
}

/// Peers currently shared. Tests use this.
pub fn shared_peers(shared_root: &Path) -> Vec<Peer> {
    p2p::peers(&shared_pairing(shared_root))
}

/// Leave a wake mark when background sync is on. Writes nothing when it is off. Does not open a network connection.
pub fn leave_wake(shared_root: &Path) -> Result<bool, String> {
    if !background_enabled(shared_root) {
        return Ok(false);
    }
    let inbox = shared_pairing(shared_root).join("inbox");
    std::fs::create_dir_all(&inbox).map_err(|e| e.to_string())?;
    std::fs::write(inbox.join("wake"), b"1").map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fuwa-share-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_new_app_uses_the_key_and_devices_from_the_first_one() {
        let root = tmp("root");
        let plan = tmp("plan");
        let note = tmp("note");
        let first = adopt_keys(&plan, &root).unwrap();
        let second = adopt_keys(&note, &root).unwrap();
        assert_eq!(first.public, second.public);
        let friend = p2p::keys(&tmp("friend")).unwrap();
        p2p::remember(&plan, Peer {
            id: friend.id(), name: "Phone".into(), key: p2p::hex(&friend.public), since: 1,
            host: "192.168.1.5".into(), port: 47323, app_id: "fuwa-plan".into(),
            last: 2, version: "1.2.3".into(), ..Peer::default()
        }).unwrap();
        share_peers(&plan, &root).unwrap();
        share_peers(&note, &root).unwrap();
        let imported = p2p::peers(&note).into_iter().find(|p| p.id == friend.id()).unwrap();
        assert_eq!(imported.host, "192.168.1.5");
        assert_eq!(imported.port, crate::app().tcp_port);
        assert_eq!(imported.last, 0);
        assert!(imported.version.is_empty() && imported.app_id.is_empty());
        assert_eq!(p2p::peers(&plan)[0].port, 47323);
    }

    #[test]
    fn background_defaults_on_with_peers_respects_opt_out_and_a_bundle_copies() {
        let root = tmp("bg");
        assert!(!background_enabled(&root));
        assert!(windows_startup_line(&root, Path::new("Fuwa.exe")).is_empty());
        let friend = p2p::keys(&tmp("friend")).unwrap();
        p2p::remember(&shared_pairing(&root), Peer { id: friend.id(), name: "Phone".into(), key: p2p::hex(&friend.public), since: 1, ..Peer::default() }).unwrap();
        assert!(background_enabled(&root));
        ensure_background_default(&root).unwrap();
        assert!(shared_pairing(&root).join(BG_NAME).is_file());
        set_background(&root, false).unwrap();
        assert!(!background_enabled(&root));
        set_background(&root, true).unwrap();
        assert!(background_enabled(&root));
        assert!(windows_startup_line(&root, Path::new("Fuwa.exe")).contains("--fuwa-background"));
        set_background(&root, false).unwrap();
        assert!(!background_enabled(&root));
        assert!(!leave_wake(&root).unwrap());
        assert!(!shared_pairing(&root).join("inbox").join("wake").is_file());
        set_background(&root, true).unwrap();
        assert!(leave_wake(&root).unwrap());
        assert_eq!(std::fs::read(shared_pairing(&root).join("inbox").join("wake")).unwrap(), b"1");

        register_bundle(&root, "fuwa-plan", "Fuwa Plan", b"plan-bytes").unwrap();
        register_bundle(&root, "fuwa-note", "Fuwa Note", b"note-bytes").unwrap();
        let into = tmp("new-phone");
        let slugs = pull_bundle(&root, &into).unwrap();
        assert_eq!(slugs, vec!["fuwa-note".to_string(), "fuwa-plan".to_string()]);
        assert_eq!(std::fs::read(into.join("fuwa-plan.bin")).unwrap(), b"plan-bytes");
        assert_eq!(std::fs::read(into.join("fuwa-note.bin")).unwrap(), b"note-bytes");
    }
}
