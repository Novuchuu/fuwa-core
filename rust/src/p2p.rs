//! Syncing with a paired device over the home Wi-Fi, with no server or account.
//!
//! The PC "hosts": it listens on the local network. The phone connects to it. Pairing happens once:
//!
//! 1. The PC shows a QR code (a `<scheme>://pair?...` link with its address, port, the fingerprint of its key
//!    and a 6-digit code) and the same 6 digits as text. The code works once, for two minutes, with three tries.
//! 2. The phone connects and both run SPAKE2 with the code, so they get a shared secret without ever sending
//!    the code, and a listener on the network can't test guesses offline.
//! 3. That secret goes into a Noise handshake (XXpsk3), in which each side also proves its long-term key.
//!    From the QR link, the phone also checks that the PC's key is the one it was shown.
//! 4. The PC asks "Pair with <phone>?". On yes, each side saves the other's key.
//!
//! After that, every sync is a Noise XX handshake whose other side must be a saved key: anything else is cut off.
//! Everything after the handshake is encrypted (ChaCha20-Poly1305).
//!
//! A sync, driven by the phone:
//!   phone → PC   hello (fingerprint of the phone's copy of their last shared data)
//!   PC → phone   the PC's data and its fingerprint of that shared data
//!   (the phone merges, in the page: sync.ts)
//!   phone → PC   the merged data; the PC's page applies it
//!   both         lists of pictures and sounds; each sends the other what it's missing (newest wins)
//!
//! Finding the PC again later: the phone tries the address it last used, then asks the local network
//! (a UDP broadcast that only the paired PC answers in a useful way; it reveals nothing but its id and port).
//!
//! Phones host too, while the app is open, so two phones can pair and sync with each other the same way (one
//! shows the code, the other scans it). "PC" and "phone" below are the two roles: the one listening and the
//! one connecting. With every device syncing with whichever others are around, changes travel across all of
//! them, like a small mesh: a note written on one phone reaches the PC through another phone. Each side tells
//! the other the port it listens on (0 if none) and whether it's a phone or a computer.
//!
//! Introductions (pairing through a device you already trust): at pairing and at every sync, each side also
//! sends the list of devices it's paired with (their ids, names and public keys) and the devices that were
//! forgotten. The other side adds the ones it doesn't know yet, so pairing the tablet with the PC also pairs it
//! with the phone the PC already knows, with no code. This is safe because a list is only taken from a device
//! that has already proven it is one of yours (its key is saved), and each entry is a full public key: a device
//! added this way still has to prove it holds that key, like any paired device. Forgetting a device leaves a
//! note ("gone", with the time) that travels the same way, so the others drop it too instead of adding it back.
//! Pairing it again with a code is newer than the note, so that wins.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::mine;

const PAIR_NOISE: &str = "Noise_XXpsk3_25519_ChaChaPoly_SHA256";
const SYNC_NOISE: &str = "Noise_XX_25519_ChaChaPoly_SHA256";
/// How long a pairing code works, and how many wrong tries end it.
pub const PAIR_SECONDS: u64 = 120;
const PAIR_TRIES: u32 = 3;
/// Largest single message (the data, or one picture or sound). Sounds may be long, so this is generous.
const MAX_MESSAGE: usize = 1 << 30;
/// Noise messages are at most 65535 bytes; plaintext goes in pieces that leave room for the tag.
const CHUNK: usize = 65_000;
const IO_TIMEOUT: Duration = Duration::from_secs(20);
/// How long to try the address we already know, before asking the network where the device is.
const REMEMBERED_WAIT: Duration = Duration::from_millis(400);

/// The phone app sent over Wi-Fi by "Update from the PC" is never bigger than this.
const MAX_UPDATE: u64 = 400 << 20;
/// What `open` fails with when the formats differ: "VERSION <their version> <their format> <1 if they offer the update>".
pub const VERSION_ERR: &str = "VERSION";

/// The version and format another device says it has (old ones say nothing: 0.1.0, format 1).
fn their_version(h: &Value) -> (String, u64) {
    let v = h
        .get("v")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && v.len() <= 24 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
        .unwrap_or("0.1.0")
        .to_string();
    (v, h.get("f").and_then(Value::as_u64).unwrap_or(1))
}

pub type Res<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn random<const N: usize>() -> Res<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(err)?;
    Ok(b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/* ---------- this device's key and its paired devices ---------- */

/// This device's long-term key. Its public half identifies the device to others.
pub struct Keys {
    private: Vec<u8>,
    pub public: Vec<u8>,
}

/// A short id for a device: the start of the SHA-256 of its public key.
pub fn device_id(public: &[u8]) -> String {
    hex(&Sha256::digest(public)[..8])
}

impl Keys {
    pub fn id(&self) -> String {
        device_id(&self.public)
    }
}

/// Load this device's key from `dir/identity.key` (private then public half), making one the first time.
pub fn keys(dir: &Path) -> Res<Keys> {
    let path = dir.join("identity.key");
    if let Ok(b) = std::fs::read(&path) {
        if b.len() == 64 {
            return Ok(Keys { private: b[..32].to_vec(), public: b[32..].to_vec() });
        }
    }
    let kp = snow::Builder::new(SYNC_NOISE.parse().map_err(err)?).generate_keypair().map_err(err)?;
    std::fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join("identity.key.tmp");
    std::fs::write(&tmp, [kp.private.as_slice(), kp.public.as_slice()].concat()).map_err(err)?;
    std::fs::rename(&tmp, &path).map_err(err)?;
    Ok(Keys { private: kp.private, public: kp.public })
}

/// A device this one is paired with.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Peer {
    pub id: String,
    pub name: String,
    /// Its public key, hex.
    pub key: String,
    /// Where it was last reached (the phone keeps the PC's; the PC keeps 0 for the port).
    pub host: String,
    pub port: u16,
    /// Last successful sync (ms), 0 if never.
    pub last: u64,
    /// Its app version and sync format when last heard from ("" and 0 before it was ever reached).
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub format: u64,
    /// Phone only: the PC has the phone app for its own version and can send it ("Update from the PC").
    #[serde(default)]
    pub apk: bool,
    /// This device has a checked Windows installer for its own version, to hand to an older paired PC.
    #[serde(default)]
    pub setup: bool,
    /// How far its clock was ahead of this one's at the last sync, in seconds (negative: behind). Days are local,
    /// so a clock that is off can put sessions on the wrong day; the app warns past a few minutes.
    #[serde(default)]
    pub skew: i64,
    /// The newest app version it had heard of at the last sync, and which device has it ("" when none newer than its
    /// own). Passed along at every sync, so all paired devices learn about a new version (a small mesh).
    #[serde(default)]
    pub best_v: String,
    #[serde(default)]
    pub best_by: String,
    /// "phone" or "pc" ("" from before devices said, which on a phone means the PC it paired with).
    #[serde(default)]
    pub kind: String,
    /// When it joined your devices (ms): when it was paired with a code, on the device it paired with. Passed along
    /// with introductions; a "gone" note only removes a device that joined before it. 0 from before introductions.
    #[serde(default)]
    pub since: u64,
    /// The name of the device that introduced it, "" when it was paired here with a code.
    #[serde(default)]
    pub via: String,
    /// Its Fuwa app slug when last heard (`fuwa-plan`, …). Empty before peers started sending it.
    #[serde(default)]
    pub app_id: String,
}

/// A device that was forgotten, and when (ms). Kept and passed along so the others drop it too.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Gone {
    pub id: String,
    pub at: u64,
    /// A lost device. Introductions must not bring it back; only a new pairing with a code can.
    #[serde(default)]
    pub revoked: bool,
}

/// At most this many paired devices are taken from introductions, and this many "gone" notes kept.
const MAX_PEERS: usize = 64;
const MAX_GONE: usize = 256;
/// Paired devices not reached in this long are dropped on load (30 days).
const PEER_STALE_MS: u64 = 30 * 86_400_000;

/// What this device is, as told to the others.
pub const MY_KIND: &str = if cfg!(any(target_os = "android", target_os = "ios")) { "phone" } else { "pc" };

/// The port this device listens on, once it does (0 until then). Sent along so the other device can reach this
/// one later too: that's what lets two phones sync with each other.
static LISTEN_PORT: AtomicU16 = AtomicU16::new(0);

fn their_port(h: &Value) -> u16 {
    h.get("port").and_then(Value::as_u64).filter(|p| *p > 0 && *p <= u16::MAX as u64).map_or(0, |p| p as u16)
}

fn their_kind(h: &Value) -> String {
    match h.get("kind").and_then(Value::as_str) {
        Some("phone") => "phone".into(),
        Some("pc") => "pc".into(),
        _ => String::new(),
    }
}

fn peers_path(dir: &Path) -> PathBuf {
    dir.join("peers.json")
}

fn read_peers_raw(dir: &Path) -> Vec<Peer> {
    std::fs::read(peers_path(dir))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Peer>>(&b).ok())
        .unwrap_or_default()
}

/// Paired devices, deduplicated by public key, stale ones removed, names cleaned for display.
pub fn peers(dir: &Path) -> Vec<Peer> {
    let mut list = read_peers_raw(dir);
    if normalize_peers(&mut list, now_ms()) {
        let _ = save_peers(dir, &list);
    }
    list.into_iter().map(|mut p| {
        p.name = peer_display_name(&p);
        p
    }).collect()
}

/// Version, format and app slug for the Sync page (`sync_me` in each app).
pub fn sync_me_info() -> Value {
    json!({
        "version": crate::app().version,
        "format": crate::app().format,
        "app_id": crate::app().slug,
    })
}

fn save_peers(dir: &Path, list: &[Peer]) -> Res<()> {
    std::fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join("peers.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(list).map_err(err)?).map_err(err)?;
    std::fs::rename(&tmp, peers_path(dir)).map_err(err)
}

pub fn remember(dir: &Path, p: Peer) -> Res<()> {
    let mut list = read_peers_raw(dir);
    let _ = normalize_peers(&mut list, now_ms());
    if let Some(i) = list.iter().position(|x| x.key == p.key) {
        list[i] = merge_peer(list[i].clone(), p);
    } else {
        list.retain(|x| x.id != p.id);
        let mut p = p;
        if let Some(id) = id_for_key(&p.key) {
            p.id = id;
        }
        list.push(p);
    }
    save_peers(dir, &list)
}

const TAILNET_FILE: &str = "tailnet.json";
static TAILNET_WRITE: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize)]
struct TailnetPeer {
    address: Ipv4Addr,
    key: String,
    since: u64,
}

// Tailscale's IPv4 peer pool, except its reserved service ranges:
// https://tailscale.com/docs/reference/reserved-ip-addresses
fn is_tailnet_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, d] = ip.octets();
    a == 100 && (64..=127).contains(&b)
        && !(b == 100 && matches!(c, 0 | 100))
        && !(b == 115 && matches!(c, 92 | 93))
        && (b, c, d) != (101, 102, 103)
}

fn is_tailnet_ip(ip: std::net::IpAddr) -> bool {
    matches!(ip, std::net::IpAddr::V4(ip) if is_tailnet_ipv4(ip))
}

type TailnetPeers = std::collections::BTreeMap<String, TailnetPeer>;

fn read_tailnet(dir: &Path) -> Res<TailnetPeers> {
    crate::state::read_small(dir, TAILNET_FILE)?
        .map(|s| serde_json::from_str(&s).map_err(err))
        .transpose()
        .map(|x| x.unwrap_or_default())
}

fn eligible_tailnet_addr(entries: &TailnetPeers, peer: &Peer) -> Option<Ipv4Addr> {
    let saved = entries.get(&peer.id)?;
    (saved.key == peer.key && saved.since == peer.since && is_tailnet_ipv4(saved.address))
        .then_some(saved.address)
}

fn tailnet_peer_at(dir: &Path, ip: std::net::IpAddr) -> Option<String> {
    let std::net::IpAddr::V4(ip) = ip else { return None; };
    if !is_tailnet_ipv4(ip) {
        return None;
    }
    let entries = read_tailnet(dir).ok()?;
    let mut matches = peers(dir).into_iter().filter(|p| {
        eligible_tailnet_addr(&entries, p) == Some(ip) && !is_revoked(dir, &p.id)
    });
    let only = matches.next()?;
    matches.next().is_none().then_some(only.id)
}

/// This setting is local to this app; it never travels with introductions or data.
pub fn tailnet_address(dir: &Path, id: &str) -> Option<String> {
    let peer = peers(dir).into_iter().find(|p| p.id == id && !is_revoked(dir, id))?;
    let addr = eligible_tailnet_addr(&read_tailnet(dir).ok()?, &peer)?;
    Some(addr.to_string())
}

/// Set or remove the exact address of a device that's already paired.
pub fn set_tailnet_address(dir: &Path, id: &str, address: Option<&str>) -> Res<()> {
    let _guard = TAILNET_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut entries = read_tailnet(dir)?;
    let list = peers(dir);
    entries.retain(|id, e| list.iter().any(|p| {
        p.id == *id && p.key == e.key && p.since == e.since && !is_revoked(dir, id)
    }));
    if let Some(address) = address {
        let peer = list.iter().find(|p| p.id == id && !is_revoked(dir, id))
            .ok_or("Pair this device on Wi-Fi first.")?;
        let ip = address.trim().parse::<Ipv4Addr>().ok().filter(|ip| is_tailnet_ipv4(*ip))
            .ok_or("Enter the other device’s Tailscale IPv4 address, without a port.")?;
        if entries.iter().any(|(other, e)| other != id && e.address == ip) {
            return Err("This Tailscale address is already saved for another device.".into());
        }
        entries.insert(id.into(), TailnetPeer { address: ip, key: peer.key.clone(), since: peer.since });
    } else {
        entries.remove(id);
    }
    std::fs::create_dir_all(dir).map_err(err)?;
    let temp = dir.join(format!("{TAILNET_FILE}.{}.tmp", std::process::id()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&temp).map_err(err)?;
    let result = (|| {
        serde_json::to_writer(&mut file, &entries).map_err(err)?;
        file.sync_all().map_err(err)?;
        drop(file);
        std::fs::rename(&temp, dir.join(TAILNET_FILE)).map_err(err)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Unpair: drop the device here, and leave a "gone" note that the other devices pick up at their next sync.
pub fn forget(dir: &Path, id: &str) -> Res<()> {
    let mut list = peers(dir);
    list.retain(|x| x.id != id);
    save_peers(dir, &list)?;
    if dir.join(TAILNET_FILE).exists() {
        let _ = set_tailnet_address(dir, id, None);
    }
    let _ = std::fs::remove_file(base_path(dir, id));
    if safe_id(id) {
        let mut g = gone(dir);
        note_gone(&mut g, id, now_ms());
        save_gone(dir, &g)?;
    }
    Ok(())
}

fn revoked_path(dir: &Path) -> PathBuf {
    dir.join("revoked.json")
}

/// Ids that must not come back through an introduction. A new pairing with a code clears one.
pub fn revoked(dir: &Path) -> Vec<String> {
    std::fs::read(revoked_path(dir)).ok().and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()).unwrap_or_default()
}

pub fn is_revoked(dir: &Path, id: &str) -> bool {
    revoked(dir).iter().any(|x| x == id)
}

fn save_revoked(dir: &Path, ids: &[String]) -> Res<()> {
    std::fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join("revoked.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(ids).map_err(err)?).map_err(err)?;
    std::fs::rename(&tmp, revoked_path(dir)).map_err(err)
}

/// Remove a lost device. It cannot be introduced again. Pairing it with a code is the only way back.
pub fn revoke(dir: &Path, id: &str) -> Res<()> {
    forget(dir, id)?;
    if safe_id(id) {
        if !is_revoked(dir, id) {
            let mut ids = revoked(dir);
            ids.push(id.to_string());
            save_revoked(dir, &ids)?;
        }
        let mut g = gone(dir);
        if let Some(n) = g.iter_mut().find(|n| n.id == id) {
            n.revoked = true;
        }
        save_gone(dir, &g)?;
    }
    Ok(())
}

/// A code pairing is explicit. The device is trusted again.
pub fn unrevoke(dir: &Path, id: &str) {
    if !is_revoked(dir, id) {
        return;
    }
    let ids: Vec<String> = revoked(dir).into_iter().filter(|x| x != id).collect();
    let _ = save_revoked(dir, &ids);
}

/* ---------- introductions: pairing through a device you already trust ---------- */

fn gone_path(dir: &Path) -> PathBuf {
    dir.join("gone.json")
}

pub fn gone(dir: &Path) -> Vec<Gone> {
    std::fs::read(gone_path(dir)).ok().and_then(|b| serde_json::from_slice::<Vec<Gone>>(&b).ok()).unwrap_or_default()
}

fn save_gone(dir: &Path, list: &[Gone]) -> Res<()> {
    std::fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join("gone.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(list).map_err(err)?).map_err(err)?;
    std::fs::rename(&tmp, gone_path(dir)).map_err(err)
}

/// Add a "gone" note (keeping the newest time for a device), dropping the oldest notes past MAX_GONE.
fn note_gone(list: &mut Vec<Gone>, id: &str, at: u64) -> bool {
    if let Some(g) = list.iter_mut().find(|g| g.id == id) {
        if at <= g.at {
            return false;
        }
        g.at = at;
    } else {
        list.push(Gone { id: id.to_string(), at, revoked: false });
    }
    list.sort_by(|a, b| b.at.cmp(&a.at));
    list.truncate(MAX_GONE);
    true
}

/// What this device tells a paired device about the others: who it's paired with, and who was forgotten.
/// Goes into the "hello", "data", "version" and "paired" messages as `peers` and `gone`.
fn introductions(dir: &Path) -> (Value, Value) {
    let list: Vec<Value> = peers(dir)
        .into_iter()
        .map(|p| json!({"id": p.id, "name": p.name, "key": p.key, "kind": p.kind, "host": p.host, "port": p.port, "since": p.since}))
        .collect();
    (Value::Array(list), serde_json::to_value(gone(dir)).unwrap_or(Value::Null))
}

/// Add `peers` and `gone` to a message head.
fn with_intros(dir: &Path, mut head: Value) -> Value {
    let (p, g) = introductions(dir);
    if let Some(o) = head.as_object_mut() {
        o.insert("peers".into(), p);
        o.insert("gone".into(), g);
    }
    head
}

/// Take the introductions in a message from `from` (a device already proven to be paired: its key matched).
/// `me` is this device's id. Devices it doesn't know yet are added, with `via` set to `from_name`; devices it
/// says were forgotten are dropped, unless they joined after that. Nothing here can change the key of a device
/// already known, and nothing is taken about this device itself or about `from`.
fn take_introductions(dir: &Path, me: &str, from: &str, from_name: &str, h: &Value) {
    let now = now_ms();
    // A time from another device's clock, kept from running ahead of ours (a note dated years ahead would
    // otherwise beat every later pairing).
    let sane = |t: u64| t.min(now + 86_400_000);
    let mut list = peers(dir);
    let mut notes = gone(dir);
    let (mut peers_changed, mut gone_changed) = (false, false);

    for g in h.get("gone").and_then(Value::as_array).map(|a| &a[..]).unwrap_or(&[]).iter().take(MAX_GONE) {
        let (Some(id), Some(at)) = (g.get("id").and_then(Value::as_str), g.get("at").and_then(Value::as_u64)) else { continue };
        if !safe_id(id) || id == me || id == from {
            continue;
        }
        let at = sane(at);
        gone_changed |= note_gone(&mut notes, id, at);
        if g.get("revoked").and_then(Value::as_bool).unwrap_or(false) && !is_revoked(dir, id) {
            let mut ids = revoked(dir);
            ids.push(id.to_string());
            let _ = save_revoked(dir, &ids);
            if let Some(n) = notes.iter_mut().find(|n| n.id == id) {
                n.revoked = true;
            }
            gone_changed = true;
        }
        let drop = is_revoked(dir, id) || list.iter().any(|p| p.id == id && p.since < at);
        if drop {
            if let Some(i) = list.iter().position(|p| p.id == id) {
                list.remove(i);
                let _ = std::fs::remove_file(base_path(dir, id));
                peers_changed = true;
            }
        }
    }

    for e in h.get("peers").and_then(Value::as_array).map(|a| &a[..]).unwrap_or(&[]).iter().take(MAX_PEERS) {
        let (Some(id), Some(key)) = (e.get("id").and_then(Value::as_str), e.get("key").and_then(Value::as_str)) else { continue };
        // The id must be the one its key gives, so an entry can't pose as another device.
        let Some(raw) = unhex(key).filter(|k| k.len() == 32) else { continue };
        if !safe_id(id) || device_id(&raw) != id || id == me || id == from || is_revoked(dir, id) {
            continue;
        }
        let key = hex(&raw);
        let since = e.get("since").and_then(Value::as_u64).map_or(0, |t| t.min(now));
        if notes.iter().any(|g| g.id == id && g.at >= since) {
            continue;
        }
        if let Some(p) = list.iter_mut().find(|p| p.id == id) {
            if p.key == key && since > p.since {
                p.since = since;
                peers_changed = true;
            }
            continue;
        }
        if list.len() >= MAX_PEERS {
            continue;
        }
        let host = e.get("host").and_then(Value::as_str).filter(|h| h.parse().is_ok_and(is_local)).unwrap_or("").to_string();
        let port = their_port(e);
        list.push(Peer {
            id: id.to_string(),
            name: clean_name(e.get("name").and_then(Value::as_str), "Device"),
            key,
            host,
            port,
            kind: their_kind(e),
            since,
            via: clean_name(Some(from_name), "another device"),
            ..Default::default()
        });
        peers_changed = true;
    }

    if peers_changed {
        let _ = save_peers(dir, &list);
    }
    if gone_changed {
        let _ = save_gone(dir, &notes);
    }
}

fn touch(dir: &Path, id: &str, host: Option<(String, u16)>) {
    let mut list = peers(dir);
    if let Some(p) = list.iter_mut().find(|p| p.id == id) {
        p.last = now_ms();
        if let Some((h, port)) = host {
            p.host = h;
            p.port = port;
        }
        let _ = save_peers(dir, &list);
    }
}

/// Note what version another device has (shown on the Sync page, and decides who should update).
/// A device name from the other side, as one short line of visible text: control characters, zero-width and
/// right-to-left override characters removed (as names.ts does in the app), spaces collapsed, at most 40 characters.
fn clean_name(v: Option<&str>, fallback: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200C}' | '\u{200E}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
    };
    let s: String = v.unwrap_or("").chars().map(|c| if hidden(c) { ' ' } else { c }).collect();
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    let s = s.trim().to_string();
    if s.is_empty() { fallback.to_string() } else { s }
}

fn safe_app_id(v: Option<&str>) -> String {
    v.filter(|s| !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .unwrap_or("")
        .to_string()
}

fn their_app_id(h: &Value) -> String {
    safe_app_id(h.get("app").and_then(Value::as_str))
}

const WRONG_APP: &str = "Open the same Fuwa app on both devices and try again.";

fn matches_app(h: &Value) -> bool {
    // Older peers omitted the app slug.
    h.get("app").is_none_or(|app| app.as_str() == Some(crate::app().slug))
}

fn looks_like_raw_id(name: &str, id: &str) -> bool {
    if name.is_empty() {
        return true;
    }
    if name == id {
        return true;
    }
    if name.len() >= 6 && name.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    if name.len() >= 8 && name.bytes().all(|b| b.is_ascii_hexdigit()) && id.len() >= 8 && name.to_ascii_lowercase() == id[..name.len().min(id.len())].to_ascii_lowercase() {
        return true;
    }
    false
}

fn is_human_name(name: &str, id: &str) -> bool {
    !name.is_empty() && !looks_like_raw_id(name, id)
}

/// Readable label for the Sync page when the stored name is missing or just an id.
pub fn peer_display_name(p: &Peer) -> String {
    let stored = clean_name(Some(&p.name), "");
    if is_human_name(&stored, &p.id) {
        return stored;
    }
    let tail: String = p.id.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    if tail.is_empty() {
        "Device".into()
    } else {
        format!("Device {}", tail.to_ascii_uppercase())
    }
}

fn id_for_key(key: &str) -> Option<String> {
    let raw = unhex(key).filter(|k| k.len() == 32)?;
    Some(device_id(&raw))
}

fn stale_peer(p: &Peer, now: u64) -> bool {
    let seen = if p.last > 0 { p.last } else { p.since };
    // Ignore tiny test stamps and entries that were never reached.
    if seen < 1_000_000_000_000 {
        return false;
    }
    now.saturating_sub(seen) > PEER_STALE_MS
}

fn merge_peer(kept: Peer, other: Peer) -> Peer {
    // A new pairing proves the endpoint even before its first successful sync.
    let (newer, older) = if other.last.max(other.since) >= kept.last.max(kept.since) {
        (other.clone(), kept.clone())
    } else {
        (kept.clone(), other.clone())
    };
    let (name_a, name_b) = (clean_name(Some(&kept.name), ""), clean_name(Some(&other.name), ""));
    let id = id_for_key(&kept.key)
        .or_else(|| id_for_key(&other.key))
        .unwrap_or_else(|| newer.id.clone());
    let name = if is_human_name(&name_b, &id) {
        name_b
    } else if is_human_name(&name_a, &id) {
        name_a
    } else if !name_b.is_empty() {
        name_b
    } else {
        name_a
    };
    let key = if kept.key.is_empty() { other.key } else { kept.key };
    let mut out = newer;
    out.id = id;
    out.name = name;
    out.key = key;
    out.last = kept.last.max(other.last);
    out.since = kept.since.max(other.since);
    if out.host.is_empty() {
        out.host = older.host;
    }
    if out.port == 0 {
        out.port = older.port;
    }
    if out.kind.is_empty() {
        out.kind = older.kind;
    }
    out.via = if !out.via.is_empty() { out.via } else { older.via };
    out
}

/// Drop stale entries and fold duplicates that share a public key. Returns whether the list changed.
fn normalize_peers(list: &mut Vec<Peer>, now: u64) -> bool {
    let raw = list.clone();
    list.retain(|p| !p.key.is_empty() && id_for_key(&p.key).is_some());
    for p in list.iter_mut() {
        if let Some(id) = id_for_key(&p.key) {
            p.id = id;
        }
    }
    let mut by_key: std::collections::HashMap<String, Peer> = std::collections::HashMap::new();
    for p in list.drain(..) {
        match by_key.remove(&p.key) {
            None => by_key.insert(p.key.clone(), p),
            Some(old) => {
                let m = merge_peer(old, p);
                by_key.insert(m.key.clone(), m)
            }
        };
    }
    let mut out: Vec<Peer> = by_key.into_values().collect();
    out.retain(|p| !stale_peer(p, now));
    let changed = serde_json::to_vec(&raw).ok() != serde_json::to_vec(&out).ok();
    *list = out;
    changed
}

fn with_app(mut head: Value) -> Value {
    if let Some(o) = head.as_object_mut() {
        o.insert("app".into(), json!(crate::app().slug));
    }
    head
}

/// Their clock against ours, in seconds, from the `now` (ms) in their message; 0 when they didn't send one.
fn their_skew(h: &Value) -> i64 {
    match h.get("now").and_then(Value::as_u64) {
        Some(t) if t > 0 => ((t as i128 - now_ms() as i128) / 1000).clamp(-10_000_000, 10_000_000) as i64,
        _ => 0,
    }
}

/// Version strings compared as numbers ("0.10.0" is newer than "0.9.3").
fn version_newer(a: &str, b: &str) -> bool {
    let n = |s: &str| s.split(['.', '-']).map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (a, b) = (n(a), n(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

fn clean_version(v: Option<&str>) -> Option<String> {
    v.filter(|v| !v.is_empty() && v.len() <= 24 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
        .map(str::to_string)
}

/// The newest version this device has heard of on any paired device (theirs, or one they heard of), and who has it,
/// when it's newer than this app. Sent along at every sync.
fn peer_counts_for_version(p: &Peer) -> bool {
    let mine = crate::app().slug;
    !p.app_id.is_empty() && p.app_id == mine
}

fn best_known(dir: &Path) -> Value {
    let mut best: Option<(String, String)> = None;
    for p in peers(dir) {
        if !peer_counts_for_version(&p) {
            continue;
        }
        for (v, by) in [(p.version.clone(), peer_display_name(&p)), (p.best_v.clone(), p.best_by.clone())] {
            if v.is_empty() || !version_newer(&v, crate::app().version) {
                continue;
            }
            if best.as_ref().map_or(true, |(b, _)| version_newer(&v, b)) {
                best = Some((v, by));
            }
        }
    }
    match best {
        Some((v, by)) => json!({"v": v, "by": by}),
        None => Value::Null,
    }
}

/// The newest version the other device heard of, and who has it (cleaned like any name from outside).
fn their_best(h: &Value) -> (String, String) {
    let b = h.get("best");
    match clean_version(b.and_then(|b| b.get("v")).and_then(Value::as_str)) {
        Some(v) => (v, clean_name(b.and_then(|b| b.get("by")).and_then(Value::as_str), "another device")),
        None => (String::new(), String::new()),
    }
}

fn their_setup(h: &Value) -> bool {
    h.get("setup").and_then(Value::as_bool).unwrap_or(false)
}

fn note_version(
    dir: &Path,
    id: &str,
    name: Option<&str>,
    app_id: &str,
    version: &str,
    format: u64,
    apk: bool,
    setup: bool,
    skew: i64,
    best: (String, String),
) {
    let mut list = read_peers_raw(dir);
    if let Some(p) = list.iter_mut().find(|p| p.id == id) {
        let mut changed = false;
        if !app_id.is_empty() && p.app_id != app_id {
            p.app_id = app_id.to_string();
            changed = true;
        }
        let same_app = app_id.is_empty() || app_id == crate::app().slug;
        if let Some(n) = name {
            let n = clean_name(Some(n), "");
            if is_human_name(&n, &p.id) && p.name != n {
                p.name = n;
                changed = true;
            }
        }
        if same_app
            && (p.version != version
                || p.format != format
                || p.apk != apk
                || p.setup != setup
                || p.skew != skew
                || p.best_v != best.0
                || p.best_by != best.1)
        {
            p.version = version.to_string();
            p.format = format;
            p.apk = apk;
            p.setup = setup;
            p.skew = skew;
            p.best_v = best.0;
            p.best_by = best.1;
            changed = true;
        }
        if changed {
            let _ = save_peers(dir, &list);
        }
    }
}

/// Note whether another device is a phone or a computer (from before devices said, it stays as it was).
fn note_kind(dir: &Path, id: &str, kind: &str) {
    if kind.is_empty() {
        return;
    }
    let mut list = peers(dir);
    if let Some(p) = list.iter_mut().find(|p| p.id == id && p.kind != kind) {
        p.kind = kind.to_string();
        let _ = save_peers(dir, &list);
    }
}

/* ---------- the shared base (the data as it stood after the last sync with a device) ---------- */

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn base_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("base-{id}.json"))
}

pub fn read_base(dir: &Path, id: &str) -> Option<String> {
    if !safe_id(id) {
        return None;
    }
    std::fs::read_to_string(base_path(dir, id)).ok()
}

/// A fingerprint of the base, so both sides can tell whether they saved the same one.
fn base_fp(dir: &Path, id: &str) -> String {
    read_base(dir, id).map(|b| hex(&Sha256::digest(b.as_bytes()))).unwrap_or_default()
}

pub fn write_base(dir: &Path, id: &str, data: &str) -> Res<()> {
    if !safe_id(id) {
        return Err("bad device id".into());
    }
    std::fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join(format!("base-{id}.json.tmp"));
    std::fs::write(&tmp, data).map_err(err)?;
    std::fs::rename(&tmp, base_path(dir, id)).map_err(err)
}

/* ---------- the encrypted channel ---------- */

fn write_frame(s: &mut TcpStream, b: &[u8]) -> Res<()> {
    let len = u32::try_from(b.len()).map_err(err)?;
    s.write_all(&len.to_be_bytes()).map_err(err)?;
    s.write_all(b).map_err(err)
}

fn read_frame(s: &mut TcpStream, max: usize) -> Res<Vec<u8>> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).map_err(err)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > max {
        return Err("message too large".into());
    }
    let mut b = vec![0u8; len];
    s.read_exact(&mut b).map_err(err)?;
    Ok(b)
}

/// A connection after the handshake: everything sent is encrypted and authenticated.
pub struct Chan {
    s: TcpStream,
    noise: snow::TransportState,
    /// The other side's public key, as proven in the handshake.
    pub remote: Vec<u8>,
}

impl Chan {
    fn send_raw(&mut self, data: &[u8]) -> Res<()> {
        let mut buf = vec![0u8; 65_535];
        let total = (data.len() as u64).to_be_bytes();
        let n = self.noise.write_message(&total, &mut buf).map_err(err)?;
        write_frame(&mut self.s, &buf[..n])?;
        for piece in data.chunks(CHUNK) {
            let n = self.noise.write_message(piece, &mut buf).map_err(err)?;
            write_frame(&mut self.s, &buf[..n])?;
        }
        Ok(())
    }

    fn recv_raw(&mut self) -> Res<Vec<u8>> {
        let mut buf = vec![0u8; 65_535];
        let f = read_frame(&mut self.s, 65_535)?;
        let n = self.noise.read_message(&f, &mut buf).map_err(err)?;
        let total: [u8; 8] = buf[..n].try_into().map_err(|_| "bad message".to_string())?;
        let total = u64::from_be_bytes(total) as usize;
        if total > MAX_MESSAGE {
            return Err("message too large".into());
        }
        let mut out = Vec::with_capacity(total.min(16 << 20));
        while out.len() < total {
            let f = read_frame(&mut self.s, 65_535)?;
            let n = self.noise.read_message(&f, &mut buf).map_err(err)?;
            out.extend_from_slice(&buf[..n]);
            if out.len() > total {
                return Err("bad message".into());
            }
        }
        Ok(out)
    }

    /// Send a message: a small JSON header and an optional body of raw bytes.
    pub fn send(&mut self, head: &Value, body: &[u8]) -> Res<()> {
        let h = serde_json::to_vec(head).map_err(err)?;
        let mut m = Vec::with_capacity(4 + h.len() + body.len());
        m.extend_from_slice(&(h.len() as u32).to_be_bytes());
        m.extend_from_slice(&h);
        m.extend_from_slice(body);
        self.send_raw(&m)
    }

    pub fn recv(&mut self) -> Res<(Value, Vec<u8>)> {
        let m = self.recv_raw()?;
        if m.len() < 4 {
            return Err("bad message".into());
        }
        let hl = u32::from_be_bytes(m[..4].try_into().unwrap()) as usize;
        if 4 + hl > m.len() || hl > 1 << 20 {
            return Err("bad message".into());
        }
        let head: Value = serde_json::from_slice(&m[4..4 + hl]).map_err(err)?;
        Ok((head, m[4 + hl..].to_vec()))
    }

    /// Receive a message and check its type.
    fn expect(&mut self, t: &str) -> Res<(Value, Vec<u8>)> {
        let (h, b) = self.recv()?;
        match h.get("t").and_then(Value::as_str) {
            Some(x) if x == t => Ok((h, b)),
            _ => Err(reply_error(&h)),
        }
    }
}

/// What to say when the other side answered something other than what was expected.
fn reply_error(h: &Value) -> String {
    match h.get("t").and_then(Value::as_str) {
        Some("no") => "The other device said no.".into(),
        Some("busy") => "The other device is busy. Try again in a moment.".into(),
        Some("error") => h.get("msg").and_then(Value::as_str).unwrap_or("Sync failed.").chars().take(200).collect(),
        _ => "Unexpected reply.".into(),
    }
}

fn handshake(mut s: TcpStream, keys: &Keys, psk: Option<&[u8; 32]>, initiator: bool) -> Res<Chan> {
    s.set_read_timeout(Some(IO_TIMEOUT)).map_err(err)?;
    s.set_write_timeout(Some(IO_TIMEOUT)).map_err(err)?;
    let pattern = if psk.is_some() { PAIR_NOISE } else { SYNC_NOISE };
    let mut b = snow::Builder::new(pattern.parse().map_err(err)?).local_private_key(&keys.private).map_err(err)?;
    if let Some(k) = psk {
        b = b.psk(3, k).map_err(err)?;
    }
    let mut hs = if initiator { b.build_initiator() } else { b.build_responder() }.map_err(err)?;
    let mut buf = vec![0u8; 65_535];
    let mut payload = vec![0u8; 65_535];
    // XX: -> e ; <- e, ee, s, es ; -> s, se (+ psk)
    if initiator {
        let n = hs.write_message(&[], &mut buf).map_err(err)?;
        write_frame(&mut s, &buf[..n])?;
        let f = read_frame(&mut s, 65_535)?;
        hs.read_message(&f, &mut payload).map_err(|_| "Couldn't connect securely.".to_string())?;
        let n = hs.write_message(&[], &mut buf).map_err(err)?;
        write_frame(&mut s, &buf[..n])?;
    } else {
        let f = read_frame(&mut s, 65_535)?;
        hs.read_message(&f, &mut payload).map_err(err)?;
        let n = hs.write_message(&[], &mut buf).map_err(err)?;
        write_frame(&mut s, &buf[..n])?;
        let f = read_frame(&mut s, 65_535)?;
        hs.read_message(&f, &mut payload).map_err(|_| "Couldn't connect securely.".to_string())?;
    }
    let remote = hs.get_remote_static().ok_or("no key")?.to_vec();
    let noise = hs.into_transport_mode().map_err(err)?;
    Ok(Chan { s, noise, remote })
}

const WRONG_CODE: &str = "That code didn't work. Check it and try again.";
const EXPIRED: &str = "That code has run out. Show a new one.";

fn tagged(key: &[u8], label: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(label);
    h.update(key);
    h.finalize().into()
}

/// SPAKE2 with the pairing code: both sides end up with the same secret only if they used the same code, and
/// someone watching the network learns nothing they could use to test guesses. Each side then proves it got the
/// same secret (the PC first), so a wrong code is caught here. The result keys the Noise handshake.
fn spake(s: &mut TcpStream, code: &str, phone: bool) -> Res<[u8; 32]> {
    use spake2::{Ed25519Group, Identity, Password, Spake2};
    let (pa, pb) = (format!("{} phone", crate::app().slug), format!("{} pc", crate::app().slug));
    let (a, b) = (Identity::new(pa.as_bytes()), Identity::new(pb.as_bytes()));
    let pw = Password::new(code.as_bytes());
    let (state, out) = if phone { Spake2::<Ed25519Group>::start_a(&pw, &a, &b) } else { Spake2::<Ed25519Group>::start_b(&pw, &a, &b) };
    write_frame(s, &out)?;
    let theirs = read_frame(s, 1024)?;
    if phone && theirs == b"NOPE" {
        return Err(EXPIRED.into());
    }
    let key = state.finish(&theirs).map_err(|_| WRONG_CODE.to_string())?;
    let (pc, ph) = (tagged(&key, b"fuwa pc proof"), tagged(&key, b"fuwa phone proof"));
    if phone {
        if read_frame(s, 64)? != pc {
            return Err(WRONG_CODE.into());
        }
        write_frame(s, &ph)?;
    } else {
        write_frame(s, &pc)?;
        if read_frame(s, 64)? != ph {
            return Err(WRONG_CODE.into());
        }
    }
    Ok(tagged(&key, b"fuwa noise psk"))
}

/* ---------- pictures and sounds ---------- */

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MediaItem {
    pub key: String,
    pub kind: String,
    pub hash: String,
    pub changed: u64,
}

fn media_list(dir: &Path) -> Vec<MediaItem> {
    mine::list_detailed(dir)
        .unwrap_or_default()
        .into_iter()
        .map(|(e, hash, changed)| MediaItem { key: e.key, kind: e.kind, hash, changed })
        .collect()
}

/// What to send and what to ask for, given both lists and the keys the merged data uses.
fn plan(mine_list: &[MediaItem], theirs: &[MediaItem], wanted: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut send, mut fetch) = (Vec::new(), Vec::new());
    for k in wanted {
        let m = mine_list.iter().find(|x| &x.key == k);
        let t = theirs.iter().find(|x| &x.key == k);
        match (m, t) {
            (Some(_), None) => send.push(k.clone()),
            (None, Some(_)) => fetch.push(k.clone()),
            (Some(a), Some(b)) if a.hash != b.hash => {
                if a.changed >= b.changed {
                    send.push(k.clone())
                } else {
                    fetch.push(k.clone())
                }
            }
            _ => {}
        }
    }
    (send, fetch)
}

/// Copy bytes we already have (same hash, any key) onto `key`. True when the network does not need to carry it.
fn take_local(media: &Path, have: &[MediaItem], key: &str, hash: &str, kind: &str) -> bool {
    if hash.is_empty() {
        return false;
    }
    let Some(src) = have.iter().find(|m| m.hash == hash && m.key != key) else { return false };
    let Ok(bytes) = mine::get(media, &src.key) else { return false };
    mine::put(media, key, kind, &bytes, None).is_ok()
}

fn part_name(key: &str) -> String {
    use sha2::{Digest, Sha256};
    let hex: String = Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    format!("partial-{hex}")
}

fn part_len(media: &Path, key: &str) -> u64 {
    std::fs::metadata(media.join(format!("{}.part", part_name(key)))).map(|m| m.len()).unwrap_or(0)
}

fn partials(media: &Path, keys: &[String]) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    for k in keys {
        let n = part_len(media, k);
        if n > 0 {
            m.insert(k.clone(), json!(n));
        }
    }
    m
}

fn all_partials(media: &Path) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    let Ok(rd) = std::fs::read_dir(media) else { return m };
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(".key") {
            if !stem.starts_with("partial-") {
                continue;
            }
            let Ok(key) = std::fs::read_to_string(item.path()) else { continue };
            let n = std::fs::metadata(media.join(format!("{stem}.part"))).map(|meta| meta.len()).unwrap_or(0);
            if n > 0 && !key.is_empty() {
                m.insert(key, json!(n));
            }
        }
    }
    m
}

fn part_map(v: Option<&Value>) -> std::collections::HashMap<String, u64> {
    let mut out = std::collections::HashMap::new();
    let Some(obj) = v.and_then(Value::as_object) else { return out };
    for (k, n) in obj {
        if let Some(n) = n.as_u64() {
            out.insert(k.clone(), n);
        }
    }
    out
}

const MEDIA_CHUNK: usize = 256 * 1024;

fn send_files(c: &mut Chan, media: &Path, keys: &[String], resume: bool, offsets: &std::collections::HashMap<String, u64>) -> Res<usize> {
    let list = media_list(media);
    let mut n = 0;
    for k in keys {
        let Some(item) = list.iter().find(|x| &x.key == k) else { continue };
        let Ok(bytes) = mine::get(media, k) else { continue };
        if resume {
            let mut off = offsets.get(k).copied().unwrap_or(0) as usize;
            if off > bytes.len() {
                off = 0;
            }
            while off < bytes.len() {
                let end = (off + MEDIA_CHUNK).min(bytes.len());
                // A dropped connection stops the sync; the part file lets the next one continue.
                c.send(&json!({"t": "file", "key": k, "kind": item.kind, "hash": item.hash, "off": off, "size": bytes.len()}), &bytes[off..end])?;
                off = end;
            }
            if bytes.is_empty() {
                continue;
            }
        } else if c.send(&json!({"t": "file", "key": k, "kind": item.kind}), &bytes).is_err() {
            return Err("The file was cut off. It will continue at the next sync.".into());
        }
        n += 1;
    }
    c.send(&json!({"t": "end"}), &[])?;
    Ok(n)
}

fn accept_part(media: &Path, key: &str, kind: &str, hash: &str, off: u64, size: u64, chunk: &[u8], room: Option<u64>) -> bool {
    if key.is_empty() || size == 0 || size > (64 << 20) || off > size {
        return false;
    }
    let path = media.join(format!("{}.part", part_name(key)));
    let _ = std::fs::write(media.join(format!("{}.key", part_name(key))), key);
    let mut have = if off == 0 { Vec::new() } else { std::fs::read(&path).unwrap_or_default() };
    if have.len() as u64 != off {
        return false;
    }
    have.extend_from_slice(chunk);
    if have.len() as u64 > size {
        return false;
    }
    if have.len() as u64 == size {
        if !hash.is_empty() {
            use sha2::{Digest, Sha256};
            let got = Sha256::digest(&have).iter().map(|b| format!("{b:02x}")).collect::<String>();
            if got != hash {
                let _ = std::fs::remove_file(&path);
                return false;
            }
        }
        let ok = mine::put(media, key, kind, &have, room).is_ok();
        let _ = std::fs::remove_file(&path);
        return ok;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, &have).is_ok()
}

fn recv_files(c: &mut Chan, media: &Path, allowed: &[String], _resume: bool, room: impl Fn() -> Option<u64>) -> Res<usize> {
    let mut n = 0;
    loop {
        let (h, body) = c.recv()?;
        match h.get("t").and_then(Value::as_str) {
            Some("end") => return Ok(n),
            Some("file") => {
                let key = h.get("key").and_then(Value::as_str).unwrap_or("");
                let kind = h.get("kind").and_then(Value::as_str).unwrap_or("");
                if !allowed.iter().any(|k| k == key) {
                    continue;
                }
                let hashed = h.get("hash").and_then(Value::as_str).unwrap_or("");
                if hashed.is_empty() && h.get("off").is_none() {
                    // A whole file, the way devices spoke before resume.
                    if mine::put(media, key, kind, &body, room()).is_ok() {
                        n += 1;
                    }
                } else {
                    let off = h.get("off").and_then(Value::as_u64).unwrap_or(0);
                    let size = h.get("size").and_then(Value::as_u64).unwrap_or(body.len() as u64);
                    if accept_part(media, key, kind, hashed, off, size, &body, room()) && part_len(media, key) == 0 {
                        n += 1;
                    }
                }
            }
            _ => return Err("Unexpected reply.".into()),
        }
    }
}

/* ---------- the PC side ---------- */

/// What the PC's page answers during pairing and syncing. In the app this goes to the page and waits for it;
/// in tests it's a stand-in.
pub trait Host: Send + Sync {
    /// "Pair with <name>?" Blocks until answered (or times out with no).
    fn pair_request(&self, id: &str, name: &str) -> bool;
    /// The PC's synced data (JSON), after saving anything pending. None if it can't sync right now.
    fn begin(&self, id: &str) -> Option<String>;
    /// The merged data to apply; also becomes the new base. True once applied.
    fn merged(&self, id: &str, data: String) -> bool;
    /// Sync finished (pictures and sounds may have arrived).
    fn done(&self, id: &str, ok: bool, files: usize);
    /// The phone app this PC can hand to a paired phone ("Update from the PC"): the APK for this same version,
    /// when this PC has one. None on most PCs.
    fn phone_app(&self) -> Option<PathBuf> {
        None
    }
}

/// The current pairing code on the PC, while the QR code is showing.
#[derive(Clone)]
struct Pairing {
    code: String,
    until: Instant,
    misses: u32,
}

pub struct HostState {
    pub dir: PathBuf,
    pub media: PathBuf,
    /// This device's name, shown to the other side. A phone's comes from the page, so it can change.
    name: Mutex<String>,
    /// The port it listens on (set by `listen`).
    pub port: AtomicU16,
    pairing: Mutex<Option<Pairing>>,
    pub stop: AtomicBool,
}

/// What the PC shows while pairing: the link in the QR code, the code itself and the picture of the QR code.
#[derive(Serialize, Debug)]
pub struct PairOffer {
    pub link: String,
    pub host: String,
    pub code: String,
    pub svg: String,
    pub seconds: u64,
}

impl HostState {
    /// Start accepting one pairing for PAIR_SECONDS. Returns what to show.
    pub fn offer(&self, keys: &Keys) -> Res<PairOffer> {
        let r = random::<4>()?;
        let code = format!("{:06}", u32::from_be_bytes(r) % 1_000_000);
        let ip = lan_ip().ok_or("Connect to a local Wi-Fi network or hotspot to show a pairing code.")?;
        let link = format!(
            "{}://pair?h={ip}&p={}&k={}&c={code}&n={}",
            crate::app().scheme,
            self.port.load(Ordering::Relaxed),
            hex(&Sha256::digest(&keys.public)[..16]),
            urlencode(&self.name())
        );
        let link = if MY_KIND == "phone" { link + "&t=phone" } else { link };
        let svg = qrcode::QrCode::new(link.as_bytes())
            .map_err(err)?
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(240, 240)
            .dark_color(qrcode::render::svg::Color("#2c2b36"))
            .light_color(qrcode::render::svg::Color("#ffffff"))
            .build();
        *self.pairing.lock().unwrap() = Some(Pairing { code: code.clone(), until: Instant::now() + Duration::from_secs(PAIR_SECONDS), misses: 0 });
        Ok(PairOffer { link, host: ip, code, svg, seconds: PAIR_SECONDS })
    }

    pub fn name(&self) -> String {
        self.name.lock().unwrap().clone()
    }

    pub fn set_name(&self, name: &str) {
        let n = clean_name(Some(name), "");
        if !n.is_empty() {
            *self.name.lock().unwrap() = n;
        }
    }

    pub fn cancel_offer(&self) {
        *self.pairing.lock().unwrap() = None;
    }

    fn current_code(&self) -> Option<String> {
        let mut g = self.pairing.lock().unwrap();
        match g.as_ref() {
            Some(p) if Instant::now() < p.until => Some(p.code.clone()),
            _ => {
                *g = None;
                None
            }
        }
    }

    fn offering(&self) -> bool {
        self.pairing.lock().unwrap().as_ref().is_some_and(|p| Instant::now() < p.until)
    }

    fn missed(&self) {
        let mut g = self.pairing.lock().unwrap();
        if let Some(p) = g.as_mut() {
            p.misses += 1;
            if p.misses >= PAIR_TRIES {
                *g = None;
            }
        }
    }
}

pub fn host_state(dir: PathBuf, media: PathBuf, name: String) -> Arc<HostState> {
    Arc::new(HostState { dir, media, name: Mutex::new(name), port: AtomicU16::new(0), pairing: Mutex::new(None), stop: AtomicBool::new(false) })
}

const LISTEN_BIND_TRIES: u32 = 8;
const LISTEN_BIND_WAIT: Duration = Duration::from_millis(250);

fn bind_listen_port(port: u16) -> Res<TcpListener> {
    use std::io::ErrorKind::AddrInUse;
    for attempt in 0..LISTEN_BIND_TRIES {
        match TcpListener::bind(("0.0.0.0", port)) {
            Ok(l) => return Ok(l),
            Err(e) if e.kind() == AddrInUse && attempt + 1 < LISTEN_BIND_TRIES => {
                std::thread::sleep(LISTEN_BIND_WAIT);
            }
            Err(e) if e.kind() == AddrInUse => {
                return Err(format!(
                    "Port {port} is already in use (another program or Fuwa app). Close it and try pairing again."
                ));
            }
            Err(e) => return Err(err(e)),
        }
    }
    Err(format!("Port {port} is already in use (another program or Fuwa app). Close it and try pairing again."))
}

/// Listen for paired devices (and pairings while a code is showing). Returns the port actually used.
pub fn listen(state: Arc<HostState>, ui: Arc<dyn Host>, keys: Keys, port: u16) -> Res<u16> {
    let listener = if port == 0 {
        TcpListener::bind(("0.0.0.0", 0)).map_err(err)?
    } else {
        bind_listen_port(port)?
    };
    let port = listener.local_addr().map_err(err)?.port();
    state.port.store(port, Ordering::Relaxed);
    LISTEN_PORT.store(port, Ordering::Relaxed);
    let keys = Arc::new(keys);
    let st = state.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if st.stop.load(Ordering::Relaxed) {
                break;
            }
            let Ok(s) = conn else { continue };
            // One device at a time keeps it simple; a second waits for the first to finish.
            let _ = serve(&st, ui.as_ref(), &keys, s);
        }
    });
    Ok(port)
}

/// Answer "where is the Fuwa Focus PC?" broadcasts with this PC's id, port and whether it's showing a pairing code.
pub fn answer_discovery(state: Arc<HostState>, id: String, port: u16) -> Res<()> {
    let sock = UdpSocket::bind(("0.0.0.0", crate::app().discovery_port)).map_err(err)?;
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        while !state.stop.load(Ordering::Relaxed) {
            if let Ok((n, from)) = sock.recv_from(&mut buf) {
                if &buf[..n] == b"FUWA?1" && is_local(from.ip()) {
                    let flag = if state.offering() { "pairing" } else { "-" };
                    let _ = sock.send_to(format!("FUWA!1 {id} {port} {flag}").as_bytes(), from);
                }
            }
        }
    });
    Ok(())
}

fn incoming_peer(dir: &Path, source: std::net::IpAddr, local: std::net::IpAddr) -> Res<Option<String>> {
    if accepts_peer_ip(source) {
        return Ok(None);
    }
    if !is_tailnet_ip(local) {
        return Err("That connection isn't on this network.".into());
    }
    tailnet_peer_at(dir, source).map(Some).ok_or_else(|| "That Tailscale address isn't enabled.".into())
}

fn accepts_transport_mode(tailnet: bool, mode: &[u8]) -> bool {
    !tailnet || mode == b"SYNC"
}

fn serve(st: &HostState, ui: &dyn Host, keys: &Keys, mut s: TcpStream) -> Res<()> {
    s.set_read_timeout(Some(IO_TIMEOUT)).map_err(err)?;
    let ip = s.peer_addr().map_err(err)?.ip();
    let peer_ip = ip.to_string();
    let remote_peer = incoming_peer(&st.dir, ip, s.local_addr().map_err(err)?.ip())?;
    let mode = read_frame(&mut s, 16)?;
    if !accepts_transport_mode(remote_peer.is_some(), &mode) {
        return Err("Pairing and updates require the local network.".into());
    }
    match mode.as_slice() {
        b"PAIR" => {
            let Some(code) = st.current_code() else {
                // Read the phone's opening so it gets the answer rather than a cut connection.
                let _ = read_frame(&mut s, 1024);
                let _ = write_frame(&mut s, b"NOPE");
                return Err("not pairing".into());
            };
            let psk = match spake(&mut s, &code, false) {
                Ok(k) => k,
                Err(e) => {
                    st.missed();
                    return Err(e);
                }
            };
            let mut c = handshake(s, keys, Some(&psk), false)?;
            let (h, _) = c.expect("hello")?;
            let name = clean_name(h.get("name").and_then(Value::as_str), "Phone");
            let (port, kind) = (their_port(&h), their_kind(&h));
            let id = device_id(&c.remote);
            st.cancel_offer();
            if !ui.pair_request(&id, &name) {
                c.send(&json!({"t": "no"}), &[])?;
                return Ok(());
            }
            unrevoke(&st.dir, &id);
            remember(&st.dir, Peer {
                id: id.clone(), name: name.clone(), key: hex(&c.remote), host: peer_ip, port, kind,
                since: now_ms(), app_id: crate::app().slug.into(), ..Default::default()
            })?;
            // Tell it about this device's other devices first, so they aren't sent back to it as new.
            c.send(&with_intros(&st.dir, json!({"t": "paired", "name": st.name(), "id": keys.id(), "kind": MY_KIND})), &[])?;
            take_introductions(&st.dir, &keys.id(), &id, &name, &h);
            Ok(())
        }
        b"SYNC" | b"UPDT" | b"PCUP" => {
            let mut c = handshake(s, keys, None, false)?;
            let id = device_id(&c.remote);
            let known = peers(&st.dir).into_iter().find(|p| p.id == id && unhex(&p.key).as_deref() == Some(&c.remote[..]));
            if known.is_none() || is_revoked(&st.dir, &id)
                || remote_peer.as_ref().is_some_and(|remote| {
                    remote != &id || tailnet_peer_at(&st.dir, ip).as_ref() != Some(remote)
                })
            {
                let _ = c.send(&json!({"t": "error", "msg": "That device doesn't know this one any more. Pair again."}), &[]);
                return Err("unknown device".into());
            }
            if mode.as_slice() == b"UPDT" {
                return send_update(&st.dir, ui, &mut c);
            }
            if mode.as_slice() == b"PCUP" {
                return send_pc_setup(&st.dir, &mut c);
            }
            let result = host_sync(st, ui, &mut c, &id, &keys.id(), &known.map(|p| p.name).unwrap_or_default());
            ui.done(&id, result.is_ok(), result.as_ref().map_or(0, |r| r.0));
            if let Ok((_, port)) = result {
                touch(&st.dir, &id, remote_peer.is_none().then_some((peer_ip, port)));
            }
            result.map(|_| ())
        }
        _ => Err("bad request".into()),
    }
}

/// Sorted-key JSON, the same text the page writes for a delta's full document.
pub(crate) fn canonical(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(canonical).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys.iter().filter_map(|k| o.get(*k).map(|val| format!("{}:{}", serde_json::to_string(k).unwrap_or_default(), canonical(val)))).collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

fn as_id_list(v: &Value) -> Vec<(String, Value)> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|item| item.get("id").and_then(Value::as_str).map(|id| (id.to_string(), item.clone())))
                .collect()
        })
        .unwrap_or_default()
}

/// A delta becomes the full document when it names the base both devices still share. Otherwise the text is unchanged.
fn expand_if_delta(dir: &Path, id: &str, text: &str) -> Res<String> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Ok(text.to_string()) };
    if v.get("_delta").and_then(Value::as_u64) != Some(1) {
        return Ok(text.to_string());
    }
    let want = v.get("_base").and_then(Value::as_str).unwrap_or("");
    if want.is_empty() || want != base_fp(dir, id) {
        return Err("The delta doesn't match the last sync. It will be sent in full next time.".into());
    }
    let Some(raw) = read_base(dir, id) else {
        return Err("The delta doesn't match the last sync. It will be sent in full next time.".into());
    };
    let mut base: Value = serde_json::from_str(&raw).unwrap_or(Value::Object(serde_json::Map::new()));
    let obj = base.as_object_mut().ok_or("bad base")?;
    if let Some(drop) = v.get("drop").and_then(Value::as_array) {
        for k in drop.iter().filter_map(Value::as_str) {
            obj.remove(k);
        }
    }
    if let Some(fields) = v.get("fields").and_then(Value::as_object) {
        for (k, val) in fields {
            obj.insert(k.clone(), val.clone());
        }
    }
    if let Some(lists) = v.get("lists").and_then(Value::as_object) {
        for (k, spec) in lists {
            let cur = obj.get(k).cloned().unwrap_or(Value::Array(vec![]));
            let mut rows = as_id_list(&cur);
            let dels: std::collections::HashSet<String> = spec.get("del").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            rows.retain(|(id, _)| !dels.contains(id));
            let puts = spec.get("put").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut order: Vec<String> = rows.iter().map(|(id, _)| id.clone()).collect();
            let mut map: std::collections::HashMap<String, Value> = rows.into_iter().collect();
            for row in puts {
                let Some(id) = row.get("id").and_then(Value::as_str).map(|s| s.to_string()) else { continue };
                if !order.contains(&id) {
                    order.push(id.clone());
                }
                map.insert(id, row);
            }
            let list: Vec<Value> = order.into_iter().filter_map(|id| map.remove(&id)).collect();
            obj.insert(k.clone(), Value::Array(list));
        }
    }
    if let Some(fp) = v.get("_fp").cloned() {
        obj.insert("_fp".into(), fp);
    }
    Ok(canonical(&base))
}

/// Returns how many files moved, and the port the other device listens on (0 if it doesn't).
fn host_sync(st: &HostState, ui: &dyn Host, c: &mut Chan, id: &str, me: &str, their_name: &str) -> Res<(usize, u16)> {
    let (h, _) = c.expect("hello")?;
    if !matches_app(&h) {
        c.send(&json!({"t": "error", "msg": WRONG_APP}), &[])?;
        return Err(WRONG_APP.into());
    }
    crate::away::note_key(&st.dir, me, id, &h);
    // Answer with this device's list as it was, then take theirs.
    let intros = introductions(&st.dir);
    take_introductions(&st.dir, me, id, their_name, &h);
    let add = |mut head: Value| {
        if let Some(o) = head.as_object_mut() {
            o.insert("peers".into(), intros.0.clone());
            o.insert("gone".into(), intros.1.clone());
        }
        head
    };
    let their_listen = their_port(&h);
    note_kind(&st.dir, id, &their_kind(&h));
    let (version, format) = their_version(&h);
    let peer_name = h.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or(their_name);
    note_version(
        &st.dir,
        id,
        Some(peer_name),
        &their_app_id(&h),
        &version,
        format,
        false,
        their_setup(&h),
        their_skew(&h),
        their_best(&h),
    );
    let apk = ui.phone_app().is_some();
    let setup = crate::release::has_setup(&st.dir);
    let (their_compat, their_delta, their_media) = caps(&h);
    if format != crate::app().format && !their_compat {
        // Different data formats, and this device did not say it can keep unknown fields. Nothing is exchanged.
        let head = with_app(crate::away::attach(
            &st.dir,
            json!({
                "t": "version",
                "v": crate::app().version,
                "f": crate::app().format,
                "apk": apk,
                "setup": setup,
                "now": now_ms(),
                "best": best_known(&st.dir),
                "compat": 1,
                "delta": 1,
                "media": 1
            }),
        ));
        c.send(&add(head), &[])?;
        return Err("different version".into());
    }
    let Some(data) = ui.begin(id) else {
        c.send(&json!({"t": "busy"}), &[])?;
        return Err("busy".into());
    };
    let head = with_app(crate::away::attach(
        &st.dir,
        json!({
            "t": "data",
            "base": base_fp(&st.dir, id),
            "v": crate::app().version,
            "f": crate::app().format,
            "apk": apk,
            "setup": setup,
            "now": now_ms(),
            "best": best_known(&st.dir),
            "kind": MY_KIND,
            "compat": 1,
            "delta": if their_delta { 1 } else { 0 },
            "media": if their_media { 1 } else { 0 }
        }),
    ));
    c.send(&add(head), data.as_bytes())?;
    let (h, merged) = c.recv()?;
    match h.get("t").and_then(Value::as_str) {
        Some("merged") => {}
        Some("cancel") => return Err("cancelled".into()),
        _ => return Err("Unexpected reply.".into()),
    }
    let merged = String::from_utf8(merged).map_err(err)?;
    let merged = expand_if_delta(&st.dir, id, &merged)?;
    if !ui.merged(id, merged.clone()) {
        c.send(&json!({"t": "error", "msg": "The other device couldn't save the result."}), &[])?;
        return Err("not applied".into());
    }
    write_base(&st.dir, id, &merged)?;
    c.send(&json!({"t": "ok"}), &[])?;
    // Pictures and sounds.
    let (mh, _) = c.expect("media")?;
    let phone_list: Vec<MediaItem> = serde_json::from_value(mh.get("list").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    let mine_list = media_list(&st.media);
    c.send(&json!({"t": "media", "list": mine_list, "part": all_partials(&st.media)}), &[])?;
    let (h, _) = c.expect("plan")?;
    let to_me: Vec<String> = serde_json::from_value(h.get("send").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    let to_them: Vec<String> = serde_json::from_value(h.get("fetch").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    let local: Vec<String> = serde_json::from_value(h.get("local").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    for key in &local {
        if let Some(item) = phone_list.iter().find(|m| &m.key == key) {
            let _ = take_local(&st.media, &mine_list, key, &item.hash, &item.kind);
        }
    }
    let parent = st.media.parent().unwrap_or(&st.media).to_path_buf();
    let parts = part_map(h.get("part"));
    let got = recv_files(c, &st.media, &to_me, their_media, || crate::state::free_space(&parent))?;
    let sent = send_files(c, &st.media, &to_them, their_media, &parts)?;
    Ok((got + sent, their_listen))
}

/// "Update from the PC": send the phone app in pieces. Android itself checks it's signed like the installed one.
/// A checked release APK is used when this PC doesn't have the project copy.
fn send_update(dir: &Path, ui: &dyn Host, c: &mut Chan) -> Res<()> {
    let from_project = ui.phone_app().and_then(|p| std::fs::read(p).ok());
    let from_release = crate::release::cached_apk(dir).and_then(|p| std::fs::read(p).ok());
    let Some(bytes) = from_project.or(from_release).filter(|b| !b.is_empty() && b.len() as u64 <= MAX_UPDATE) else {
        c.send(&json!({"t": "error", "msg": "This PC doesn't have the phone app to share."}), &[])?;
        return Err("no update".into());
    };
    c.send(&json!({"t": "update", "v": crate::app().version, "size": bytes.len()}), &[])?;
    for piece in bytes.chunks(1 << 20) {
        c.send(&json!({"t": "part"}), piece)?;
    }
    c.send(&json!({"t": "end"}), &[])?;
    Ok(())
}

/// The listening device (the updated phone) sends the checked Windows installer it saved.
fn send_pc_setup(dir: &Path, c: &mut Chan) -> Res<()> {
    let (h, _) = c.recv()?;
    if h.get("t").and_then(Value::as_str) != Some("want") {
        c.send(&json!({"t": "error", "msg": "That wasn't a request for the installer."}), &[])?;
        return Err("bad request".into());
    }
    let mine = h.get("mine").and_then(Value::as_str).unwrap_or("");
    let offer = match crate::release::load_for_send(dir, mine) {
        Ok(o) => o,
        Err(e) => {
            let msg: String = e.chars().take(160).collect();
            c.send(&json!({"t": "error", "msg": msg}), &[])?;
            return Err(e);
        }
    };
    c.send(&json!({"t": "setup", "v": offer.version, "name": offer.name, "size": offer.size}), &[])?;
    // The sums and signature travel beside the file, so a huge installer can't push them out of the header.
    c.send(&json!({"t": "sums"}), offer.sums.as_bytes())?;
    c.send(&json!({"t": "sig"}), offer.sig.as_bytes())?;
    let mut file = std::fs::File::open(&offer.path).map_err(err)?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = std::io::Read::read(&mut file, &mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        c.send(&json!({"t": "part"}), &buf[..n])?;
    }
    c.send(&json!({"t": "end"}), &[])?;
    Ok(())
}

/* ---------- the phone side ---------- */

/// What the QR code (or the code typed by hand) says about the PC.
#[derive(Deserialize, Debug, Clone)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub code: String,
    /// Fingerprint of the PC's key, from the QR code ("" when the code was typed in).
    pub key: String,
    /// The PC's name, from the QR code, to show before pairing.
    #[serde(default)]
    pub name: String,
    /// "phone" when a phone showed the code ("" for a PC, and from versions before phones could).
    #[serde(default)]
    pub kind: String,
}

/// Only addresses on the local network (or this device): a link can't send the phone anywhere on the internet.
pub fn is_local(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v) => v.is_private() || v.is_link_local() || v.is_loopback(),
        std::net::IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn connect_for(host: &str, port: u16, wait: Duration) -> Res<TcpStream> {
    let addr: SocketAddr = host
        .parse::<std::net::IpAddr>()
        .ok()
        .filter(|ip| is_local(*ip))
        .map(|ip| SocketAddr::new(ip, port))
        .ok_or("That address isn't on your local network.")?;
    TcpStream::connect_timeout(&addr, wait).map_err(|_| "Couldn't reach it. Same Wi-Fi, the phone's hotspot, or a USB cable, with the app open.".to_string())
}

fn connect(host: &str, port: u16) -> Res<TcpStream> {
    connect_for(host, port, Duration::from_secs(3))
}

/// `compat`, `delta` and `media` on a hello. Missing means an older device: full documents, same format only, whole files.
fn caps(h: &Value) -> (bool, bool, bool) {
    let on = |k: &str| match h.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_u64() == Some(1),
        _ => false,
    };
    (on("compat"), on("delta"), on("media"))
}

/// Pair with a PC. Returns it once the PC said yes.
pub fn pair(dir: &Path, keys: &Keys, t: &Target, my_name: &str) -> Res<Peer> {
    if t.code.len() != 6 || !t.code.bytes().all(|b| b.is_ascii_digit()) {
        return Err("The code is 6 digits.".into());
    }
    let mut s = connect(&t.host, t.port)?;
    s.set_read_timeout(Some(IO_TIMEOUT)).map_err(err)?;
    write_frame(&mut s, b"PAIR")?;
    let psk = spake(&mut s, &t.code, true)?;
    let mut c = handshake(s, keys, Some(&psk), true).map_err(|_| "Couldn't connect securely.".to_string())?;
    if !t.key.is_empty() && hex(&Sha256::digest(&c.remote)[..16]) != t.key {
        return Err("That isn't the device the code came from.".into());
    }
    c.send(&with_intros(dir, json!({"t": "hello", "name": my_name, "port": LISTEN_PORT.load(Ordering::Relaxed), "kind": MY_KIND})), &[])?;
    // The PC is asking its person "Pair with this phone?"; give them time.
    c.s.set_read_timeout(Some(Duration::from_secs(120))).map_err(err)?;
    let (h, _) = c.expect("paired")?;
    let name = clean_name(h.get("name").and_then(Value::as_str), "PC");
    let kind = their_kind(&h);
    let p = Peer {
        id: device_id(&c.remote), name, key: hex(&c.remote), host: t.host.clone(), port: t.port, kind,
        since: now_ms(), app_id: crate::app().slug.into(), ..Default::default()
    };
    unrevoke(dir, &p.id);
    remember(dir, p.clone())?;
    take_introductions(dir, &keys.id(), &p.id, &p.name, &h);
    Ok(p)
}

fn ask_network(want: impl Fn(&str, bool) -> bool) -> Option<(String, u16, String)> {
    let addrs = crate::lan::lan_ipv4_list_for_discovery();
    let mut probes = vec![(Ipv4Addr::UNSPECIFIED, crate::lan::discovery_broadcasts(&addrs))];
    for addr in addrs {
        probes.push((addr.0, crate::lan::discovery_broadcasts(&[addr])));
    }
    query_discovery(probes, crate::app().discovery_port, want)
}

fn query_discovery(
    probes: Vec<(Ipv4Addr, Vec<Ipv4Addr>)>,
    port: u16,
    want: impl Fn(&str, bool) -> bool,
) -> Option<(String, u16, String)> {
    // Replies are unicast to each probe's source port. Keep every sending socket listening.
    let sockets: Vec<_> = probes.into_iter().filter_map(|(ip, targets)| {
        let sock = UdpSocket::bind((ip, 0)).ok()?;
        sock.set_broadcast(true).ok()?;
        sock.set_nonblocking(true).ok()?;
        Some((sock, targets))
    }).collect();
    if sockets.is_empty() {
        return None;
    }
    let mut buf = [0u8; 128];
    for _ in 0..4 {
        for (sock, targets) in &sockets {
            for target in targets {
                let _ = sock.send_to(b"FUWA?1", (*target, port));
            }
        }
        let until = Instant::now() + Duration::from_millis(400);
        while Instant::now() < until {
            for (sock, _) in &sockets {
                let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
                if !is_local(from.ip()) {
                    continue;
                }
                let Ok(msg) = std::str::from_utf8(&buf[..n]) else { continue };
                let parts: Vec<_> = msg.split(' ').collect();
                let ["FUWA!1", id, port, flag] = parts[..] else { continue };
                let Ok(port) = port.parse::<u16>() else { continue };
                if port != 0 && safe_id(id) && want(id, flag == "pairing") {
                    return Some((from.ip().to_string(), port, id.to_string()));
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    None
}

/// Where a paired PC is now.
pub fn discover(id: &str) -> Option<(String, u16)> {
    ask_network(|x, _| x == id).map(|(h, p, _)| (h, p))
}

/// Pair with the PC on this network that's showing a code, from the code typed in by hand.
pub fn pair_code(dir: &Path, keys: &Keys, code: &str, my_name: &str) -> Res<Peer> {
    let me = keys.id();
    let (host, port, _) = ask_network(|id, pairing| pairing && id != me)
        .ok_or("Couldn't find the other device. Check that both are on the same Wi-Fi, or enter the address shown with the code.")?;
    pair(dir, keys, &Target { host, port, code: code.to_string(), key: String::new(), name: String::new(), kind: String::new() }, my_name)
}

/// An open sync with a PC, between getting its data and sending back the merged result.
pub struct Session {
    pub peer: Peer,
    c: Chan,
    host: (String, u16),
    /// The other device can take a delta and resume a file. Older devices leave this false.
    resume: bool,
}

/// What the phone's page gets to merge.
#[derive(Serialize, Debug)]
pub struct Opened {
    /// The PC's synced data (JSON).
    pub data: String,
    /// The data as both last agreed on it, when both still have the same copy; otherwise the merge keeps everything.
    pub base: Option<String>,
    /// The other device accepts a delta of the merged document. Older devices omit this.
    #[serde(default)]
    pub delta: bool,
    /// The other device will sync even when the save formats differ, keeping fields it does not know.
    #[serde(default)]
    pub compat: bool,
}

fn peer_port(peer: &Peer) -> u16 {
    // Older shared pairings copied the first app's port, sometimes before it sent an app id.
    if peer.port == 0 || (!peer.app_id.is_empty() && peer.app_id != crate::app().slug)
        || (peer.app_id.is_empty() && matches!(peer.port, 47321 | 47323 | 47325 | 47331))
    {
        crate::app().tcp_port
    } else {
        peer.port
    }
}

/// Reach a paired device and prove it's the same one.
/// The last address, then discovery, then an address the person typed, then a hotspot or USB gateway.
/// A public address is never dialled. The paired key still has to match.
fn reach(dir: &Path, keys: &Keys, peer_id: &str, mode: &[u8], allow_tailnet: bool) -> Res<(Peer, Chan, (String, u16))> {
    let peer = peers(dir).into_iter().find(|p| p.id == peer_id).ok_or("Not paired with that device.")?;
    if is_revoked(dir, peer_id) {
        return Err("Not paired with that device.".into());
    }
    let key = unhex(&peer.key).ok_or("bad key")?;
    let fallback = peer_port(&peer);
    let mut last = "Couldn't reach it. Same Wi-Fi, the phone's hotspot, or a USB cable, with the app open.".to_string();
    let mut try_one = |host: &str, port: u16, wait: Duration| -> Option<(Chan, (String, u16))> {
        if port == 0 {
            return None;
        }
        let Ok((host, _)) = crate::near::accept_host(host) else { return None };
        let mut s = connect_for(&host, port, wait).ok()?;
        if write_frame(&mut s, mode).is_err() {
            return None;
        }
        match handshake(s, keys, None, true) {
            Ok(c) if c.remote == key => Some((c, (host, port))),
            Ok(_) => {
                last = "That isn't the device you paired with.".into();
                None
            }
            Err(e) => {
                last = e;
                None
            }
        }
    };
    if let Some((c, host)) = try_one(&peer.host, fallback, REMEMBERED_WAIT) {
        return Ok((peer, c, host));
    }
    if let Some((h, p)) = discover(&peer.id) {
        if let Some((c, host)) = try_one(&h, p, Duration::from_secs(3)) {
            return Ok((peer, c, host));
        }
    }
    for host in crate::near::direct_hosts(dir).into_iter().chain(crate::near::near_hosts()) {
        if let Some((c, host)) = try_one(&host, fallback, REMEMBERED_WAIT) {
            return Ok((peer, c, host));
        }
    }
    // This is available only to an explicit Sync now, and only for this peer.
    if allow_tailnet && mode == b"SYNC" {
        if let Some(host) = tailnet_address(dir, peer_id) {
            let port = crate::app().tcp_port;
            let ip = host.parse::<Ipv4Addr>().map_err(err)?;
            let addr = SocketAddr::from((ip, port));
            // UDP connect selects a source address but sends no packets.
            let route = UdpSocket::bind(("0.0.0.0", 0)).and_then(|s| {
                s.connect(addr)?;
                s.local_addr()
            });
            if route.is_ok_and(|local| local.ip() != addr.ip() && is_tailnet_ip(local.ip())) {
                if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
                    if s.local_addr().is_ok_and(|local| local.ip() != addr.ip() && is_tailnet_ip(local.ip())) {
                        write_frame(&mut s, mode)?;
                        let c = handshake(s, keys, None, true)?;
                        if c.remote != key {
                            return Err("That isn't the device you paired with.".into());
                        }
                        if tailnet_address(dir, peer_id).as_deref() != Some(host.as_str()) {
                            return Err("Tailscale sync isn't enabled for that device.".into());
                        }
                        return Ok((peer, c, (host, port)));
                    }
                }
            }
            return Err("Couldn't reach the Tailscale address. Check both devices are connected and the other app is available.".into());
        }
    }
    Err(last)
}

/// Pair using an address the person typed (a hotspot gateway or the USB tether address).
pub fn pair_at(dir: &Path, keys: &Keys, host: &str, code: &str, my_name: &str) -> Res<Peer> {
    let (host, port) = crate::near::accept_host(host)?;
    let port = port.unwrap_or(crate::app().tcp_port);
    crate::near::remember_direct(dir, &host)?;
    pair(dir, keys, &Target { host, port, code: code.to_string(), key: String::new(), name: String::new(), kind: String::new() }, my_name)
}

pub fn open(dir: &Path, keys: &Keys, peer_id: &str) -> Res<(Session, Opened)> {
    open_using(dir, keys, peer_id, false)
}

/// Same data sync as [open], with an explicit per-peer Tailscale fallback.
pub fn open_with_tailnet(dir: &Path, keys: &Keys, peer_id: &str) -> Res<(Session, Opened)> {
    open_using(dir, keys, peer_id, true)
}

fn open_using(dir: &Path, keys: &Keys, peer_id: &str, allow_tailnet: bool) -> Res<(Session, Opened)> {
    let (peer, mut c, host) = reach(dir, keys, peer_id, b"SYNC", allow_tailnet)?;
    let hello = with_intros(dir, with_app(crate::away::attach(dir, json!({
        "t": "hello", "v": crate::app().version, "f": crate::app().format,
        "setup": crate::release::has_setup(dir), "now": now_ms(), "best": best_known(dir),
        "port": LISTEN_PORT.load(Ordering::Relaxed), "kind": MY_KIND, "compat": 1, "delta": 1, "media": 1
    }))));
    // An introduced peer that doesn't know us yet can close during either half of the exchange.
    let (h, data) = c.send(&hello, &[]).and_then(|_| c.recv()).map_err(|e| not_known_yet(&peer).unwrap_or(e))?;
    let t = h.get("t").and_then(Value::as_str);
    if t == Some("version") || t == Some("data") {
        if !matches_app(&h) {
            let _ = c.send(&json!({"t": "cancel"}), &[]);
            return Err(WRONG_APP.into());
        }
        take_introductions(dir, &keys.id(), &peer.id, &peer.name, &h);
        crate::away::note_key(dir, &keys.id(), &peer.id, &h);
        let (version, format) = their_version(&h);
        let apk = h.get("apk").and_then(Value::as_bool).unwrap_or(false);
        note_version(
            dir,
            &peer.id,
            h.get("name").and_then(Value::as_str),
            &their_app_id(&h),
            &version,
            format,
            apk,
            their_setup(&h),
            their_skew(&h),
            their_best(&h),
        );
        let (compat, _, _) = caps(&h);
        // An older device still refuses a different format. One that says compat will sync and keep unknown fields.
        if format != crate::app().format && !compat {
            if t == Some("data") {
                let _ = c.send(&json!({"t": "cancel"}), &[]);
            }
            return Err(format!("{VERSION_ERR} {version} {format} {}", u8::from(apk)));
        }
    }
    if t != Some("data") {
        if t == Some("error") {
            if let Some(m) = not_known_yet(&peer) {
                return Err(m);
            }
        }
        return Err(reply_error(&h));
    }
    note_kind(dir, &peer.id, &their_kind(&h));
    let theirs = h.get("base").and_then(Value::as_str).unwrap_or("");
    let base = if !theirs.is_empty() && base_fp(dir, &peer.id) == theirs { read_base(dir, &peer.id) } else { None };
    let data = String::from_utf8(data).map_err(err)?;
    let (compat, delta, media) = caps(&h);
    Ok((Session { peer, c, host, resume: media }, Opened { data, base, delta, compat }))
}

/// A device that was introduced and has never synced with this one may not have heard of this one yet (it hears
/// at its own next sync with a device that knows both). Say that, rather than "Pair again".
fn not_known_yet(peer: &Peer) -> Option<String> {
    (!peer.via.is_empty() && peer.last == 0).then(|| format!("{} doesn't know this device yet. It will after it syncs with {}.", peer.name, peer.via))
}

/// Send the merged data. Once this returns, the PC has applied it, and the phone should apply it too.
pub fn send_merged(s: &mut Session, merged: &str) -> Res<()> {
    s.c.send(&json!({"t": "merged"}), merged.as_bytes())?;
    s.c.expect("ok")?;
    Ok(())
}

/// After the phone has applied and saved the merged data: remember it as the shared base, then swap pictures
/// and sounds. `wanted` is every media key the merged data uses.
///
/// The base is only written here, after both sides saved, so if anything stops in between, the two bases
/// differ and the next sync keeps everything rather than counting anything twice.
pub fn finish(dir: &Path, media: &Path, mut s: Session, merged: &str, wanted: &[String]) -> Res<usize> {
    write_base(dir, &s.peer.id, merged)?;
    let mine_list = media_list(media);
    s.c.send(&json!({"t": "media", "list": mine_list}), &[])?;
    let (h, _) = s.c.expect("media")?;
    let theirs: Vec<MediaItem> = serde_json::from_value(h.get("list").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    let (mut send, mut fetch) = plan(&mine_list, &theirs, wanted);
    // Same bytes under another name: copy them here, and let the other device copy instead of receiving.
    fetch.retain(|k| theirs.iter().find(|t| &t.key == k).is_none_or(|t| !take_local(media, &mine_list, k, &t.hash, &t.kind)));
    let mut local = Vec::new();
    send.retain(|k| {
        let Some(m) = mine_list.iter().find(|m| &m.key == k) else { return false };
        if !m.hash.is_empty() && theirs.iter().any(|t| t.hash == m.hash) {
            local.push(k.clone());
            false
        } else {
            true
        }
    });
    let part = partials(media, &fetch);
    s.c.send(&json!({"t": "plan", "send": send, "fetch": fetch, "part": part, "local": local}), &[])?;
    let their_parts = part_map(h.get("part"));
    let sent = send_files(&mut s.c, media, &send, s.resume, &their_parts)?;
    let parent = media.parent().unwrap_or(media).to_path_buf();
    let got = recv_files(&mut s.c, media, &fetch, s.resume, || crate::state::free_space(&parent))?;
    touch(dir, &s.peer.id, s.host.0.parse().ok().filter(|ip| is_local(*ip)).map(|_| s.host.clone()));
    Ok(sent + got)
}

pub fn cancel(mut s: Session) {
    let _ = s.c.send(&json!({"t": "cancel"}), &[]);
}

/// "Update from the PC": fetch the phone app the paired PC offers into `out`, telling `progress(got, total)`
/// along the way. Returns the version it is. The file is only in place once it arrived whole.
pub fn get_update(dir: &Path, keys: &Keys, peer_id: &str, out: &Path, progress: impl Fn(u64, u64)) -> Res<String> {
    let (_, mut c, _) = reach(dir, keys, peer_id, b"UPDT", false)?;
    let (h, _) = c.expect("update")?;
    let (version, _) = their_version(&h);
    let total = h.get("size").and_then(Value::as_u64).unwrap_or(0);
    if total == 0 || total > MAX_UPDATE {
        return Err("The update from the PC isn't right.".into());
    }
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(err)?;
        if crate::state::free_space(parent).is_some_and(|room| room < total + (50 << 20)) {
            return Err("Not enough space on this phone for the update.".into());
        }
    }
    let tmp = out.with_extension("part");
    let mut f = std::fs::File::create(&tmp).map_err(err)?;
    let mut got = 0u64;
    progress(0, total);
    loop {
        let (h, body) = c.recv()?;
        match h.get("t").and_then(Value::as_str) {
            Some("part") => {
                got += body.len() as u64;
                if got > total {
                    let _ = std::fs::remove_file(&tmp);
                    return Err("The update from the PC isn't right.".into());
                }
                std::io::Write::write_all(&mut f, &body).map_err(err)?;
                progress(got, total);
            }
            Some("end") => break,
            _ => {
                let _ = std::fs::remove_file(&tmp);
                return Err(reply_error(&h));
            }
        }
    }
    drop(f);
    if got != total {
        let _ = std::fs::remove_file(&tmp);
        return Err("The update from the PC stopped part-way. Try again.".into());
    }
    std::fs::rename(&tmp, out).map_err(err)?;
    Ok(version)
}

/// Copy the Windows installer a paired device saved, check the signature and the checksum, and put it
/// in this device's sync folder. Does not open it. Only a device whose key is already saved can be asked,
/// and the installer has to be newer than this app.
pub fn get_setup(dir: &Path, keys: &Keys, peer_id: &str, progress: impl Fn(u64, u64)) -> Res<PathBuf> {
    pull_setup(dir, keys, peer_id, crate::app().version, progress)
}

pub(crate) fn pull_setup(dir: &Path, keys: &Keys, peer_id: &str, mine: &str, progress: impl Fn(u64, u64)) -> Res<PathBuf> {
    let (_, mut c, _) = reach(dir, keys, peer_id, b"PCUP", false)?;
    c.send(&json!({"t": "want", "mine": mine}), &[])?;
    let (h, _) = c.expect("setup")?;
    let version = h.get("v").and_then(Value::as_str).unwrap_or("").to_string();
    let name = h.get("name").and_then(Value::as_str).unwrap_or("");
    let total = h.get("size").and_then(Value::as_u64).unwrap_or(0);
    let expect = crate::release::setup_name(crate::app().slug, &version);
    if name != expect || total == 0 || total > MAX_UPDATE {
        return Err("The update from the other device isn't right.".into());
    }
    let (_h, sums_b) = c.expect("sums")?;
    let (_h, sig_b) = c.expect("sig")?;
    if sums_b.len() > 16 * 1024 || sig_b.len() > 8 * 1024 {
        return Err("The update from the other device isn't right.".into());
    }
    let sums = String::from_utf8(sums_b).map_err(|_| "The checksum from the other device isn't text.".to_string())?;
    let sig = String::from_utf8(sig_b).map_err(|_| "The signature from the other device isn't text.".to_string())?;
    let tmp_dir = dir.join("releases").join("incoming");
    std::fs::create_dir_all(&tmp_dir).map_err(err)?;
    let tmp = tmp_dir.join(format!("{expect}.part"));
    let mut f = std::fs::File::create(&tmp).map_err(err)?;
    let mut got = 0u64;
    progress(0, total);
    loop {
        let (h, body) = c.recv()?;
        match h.get("t").and_then(Value::as_str) {
            Some("part") => {
                got += body.len() as u64;
                if got > total {
                    let _ = std::fs::remove_file(&tmp);
                    return Err("The update from the other device isn't right.".into());
                }
                std::io::Write::write_all(&mut f, &body).map_err(err)?;
                progress(got, total);
            }
            Some("end") => break,
            _ => {
                let _ = std::fs::remove_file(&tmp);
                return Err(reply_error(&h));
            }
        }
    }
    drop(f);
    if got != total {
        let _ = std::fs::remove_file(&tmp);
        return Err("The update stopped part-way. Try again.".into());
    }
    let rule = if mine == crate::app().version {
        crate::release::VersionRule::NewerThanThisApp
    } else {
        crate::release::VersionRule::Baseline(mine.to_string())
    };
    crate::release::accept_installer(dir, &version, &sums, &sig, &tmp, rule)
}

/* ---------- small helpers ---------- */

/// This PC's address on the local network (the one used to reach other networks; no traffic is sent).
pub fn lan_ip() -> Option<String> {
    crate::lan::best_lan_ipv4(&crate::lan::local_ipv4_addrs(), lan_ip_via_default_route()).map(|ip| ip.to_string())
}

fn lan_ip_via_default_route() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    s.connect(("192.0.2.1", 9)).ok()?;
    let SocketAddr::V4(addr) = s.local_addr().ok()? else { return None };
    Some(*addr.ip())
}

/// Whether an incoming peer address should be served. Only internet-routable addresses are refused;
/// different private subnets on the same home router are allowed.
pub fn accepts_peer_ip(ip: std::net::IpAddr) -> bool {
    is_local(ip)
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(x) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Read a `<scheme>://pair?...` link (from the QR code) into a target.
pub fn parse_link(link: &str) -> Option<Target> {
    let prefix = format!("{}://pair?", crate::app().scheme);
    let q = link.strip_prefix(prefix.as_str())?;
    let (mut host, mut port, mut code, mut key, mut name, mut kind) = (None, None, None, String::new(), String::new(), String::new());
    for kv in q.split('&') {
        let (k, v) = kv.split_once('=')?;
        match k {
            "h" => host = Some(v.to_string()),
            "p" => port = v.parse().ok(),
            "c" => code = Some(v.to_string()),
            "k" => key = v.to_string(),
            "n" => name = urldecode(v).chars().filter(|c| !c.is_control()).take(60).collect(),
            "t" if v == "phone" => kind = "phone".into(),
            _ => {}
        }
    }
    let host = host?;
    if !is_local(host.parse().ok()?) {
        return None;
    }
    if !key.is_empty() && (key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit())) {
        return None;
    }
    let code: String = code?;
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Target { host, port: port?, code, key, name, kind })
}

#[cfg(test)]
mod tests {
    fn link(rest: &str) -> String {
        format!("{}://{rest}", crate::app().scheme)
    }
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fuwa-p2p-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn tailnet_device_addresses_never_become_lan_addresses() {
        for s in ["100.64.1.7", "100.99.100.100", "100.115.94.1", "100.127.1.8"] {
            let ip = s.parse().unwrap();
            assert!(is_tailnet_ip(ip));
            assert!(!is_local(ip));
            assert!(crate::near::accept_host(s).is_err());
        }
        for s in ["99.100.20.30", "100.63.255.255", "100.128.0.0", "100.100.0.2",
            "100.100.100.100", "100.115.92.1", "100.115.93.1", "100.101.102.103",
            "10.0.0.1", "127.0.0.1", "8.8.8.8", "fd7a:115c:a1e0::53"] {
            assert!(!is_tailnet_ip(s.parse().unwrap()), "{s}");
        }
    }

    #[test]
    fn tailnet_requires_opt_in_bound_to_one_pairing() {
        let dir = tmp("tailnet-pairing");
        let key = "01".repeat(32);
        let other_key = "02".repeat(32);
        let id = id_for_key(&key).unwrap();
        let other = id_for_key(&other_key).unwrap();
        let ip = "100.66.23.4".parse().unwrap();
        assert!(set_tailnet_address(&dir, &id, Some("100.66.23.4")).is_err());
        remember(&dir, Peer { id: id.clone(), key: key.clone(), since: 11, ..Default::default() }).unwrap();
        remember(&dir, Peer { id: other.clone(), key: other_key, since: 11, ..Default::default() }).unwrap();
        assert_eq!(tailnet_peer_at(&dir, ip), None);
        let local_tailnet = "100.66.23.5".parse().unwrap();
        assert!(incoming_peer(&dir, ip, local_tailnet).is_err());
        assert!(set_tailnet_address(&dir, &id, Some("100.66.23.4:47321")).is_err());
        set_tailnet_address(&dir, &id, Some("100.66.23.4")).unwrap();
        assert!(set_tailnet_address(&dir, &other, Some("100.66.23.4")).is_err());
        assert_eq!(tailnet_peer_at(&dir, ip), Some(id.clone()));
        assert_eq!(incoming_peer(&dir, ip, local_tailnet).unwrap(), Some(id.clone()));
        assert!(incoming_peer(&dir, ip, "192.168.1.2".parse().unwrap()).is_err());
        assert!(incoming_peer(&dir, "8.8.8.8".parse().unwrap(), local_tailnet).is_err());
        assert_eq!(incoming_peer(&dir, "192.168.1.1".parse().unwrap(), "192.168.1.2".parse().unwrap()).unwrap(), None);
        assert!(accepts_transport_mode(true, b"SYNC"));
        for mode in [b"PAIR", b"UPDT", b"PCUP"] {
            assert!(!accepts_transport_mode(true, mode));
            assert!(accepts_transport_mode(false, mode));
        }
        assert_eq!(tailnet_address(&dir, &id).as_deref(), Some("100.66.23.4"));
        assert_eq!(tailnet_address(&dir, &other), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.join(TAILNET_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        set_tailnet_address(&dir, &id, None).unwrap();
        assert_eq!(tailnet_peer_at(&dir, ip), None);
        set_tailnet_address(&dir, &id, Some("100.66.23.4")).unwrap();
        remember(&dir, Peer { id: id.clone(), key: key.clone(), since: 12, ..Default::default() }).unwrap();
        assert_eq!(tailnet_peer_at(&dir, ip), None);
        set_tailnet_address(&dir, &id, Some("100.66.23.4")).unwrap();
        revoke(&dir, &id).unwrap();
        assert_eq!(tailnet_peer_at(&dir, ip), None);
        assert_eq!(tailnet_address(&dir, &id), None);
        assert!(set_tailnet_address(&dir, &id, Some("100.66.23.4")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    struct Pc {
        answer: bool,
        data: Mutex<String>,
        applied: Mutex<Option<String>>,
        app: Mutex<Option<PathBuf>>,
    }
    impl Host for Pc {
        fn pair_request(&self, _id: &str, _name: &str) -> bool {
            self.answer
        }
        fn begin(&self, _id: &str) -> Option<String> {
            Some(self.data.lock().unwrap().clone())
        }
        fn merged(&self, _id: &str, data: String) -> bool {
            *self.applied.lock().unwrap() = Some(data);
            true
        }
        fn done(&self, _id: &str, _ok: bool, _files: usize) {}
        fn phone_app(&self) -> Option<PathBuf> {
            self.app.lock().unwrap().clone()
        }
    }

    fn start(name: &str, answer: bool) -> (Arc<HostState>, Arc<Pc>, PathBuf, u16, Keys) {
        let dir = tmp(&format!("{name}-pc"));
        let keys_pc = keys(&dir).unwrap();
        let st = host_state(dir.join("sync"), dir.join("mine"), "Test PC".into());
        let pc = Arc::new(Pc { answer, data: Mutex::new("{\"pc\":1}".into()), applied: Mutex::new(None), app: Mutex::new(None) });
        let port = listen(st.clone(), pc.clone(), keys(&dir).unwrap(), 0).unwrap();
        (st, pc, dir, port, keys_pc)
    }

    /// Pair a phone with a fresh test PC and point the phone at it. Returns (pc state, pc, pc dir, phone dir, phone keys, peer id).
    fn paired(name: &str) -> (Arc<HostState>, Arc<Pc>, PathBuf, PathBuf, Keys, String) {
        let (st, pc, pcdir, port, pc_keys) = start(name, true);
        let offer = st.offer(&pc_keys).unwrap();
        let q = offer.link.split('&').map(|kv| if kv.contains("h=") { format!("{}://pair?h=127.0.0.1", crate::app().scheme) } else if kv.starts_with("p=") { format!("p={port}") } else { kv.to_string() });
        let t = parse_link(&q.collect::<Vec<_>>().join("&")).unwrap();
        let phone = tmp(&format!("{name}-phone"));
        let phone_keys = keys(&phone).unwrap();
        let mut p = pair(&phone.join("sync"), &phone_keys, &t, "Pixel 8").unwrap();
        p.host = "127.0.0.1".into();
        p.port = port;
        remember(&phone.join("sync"), p.clone()).unwrap();
        (st, pc, pcdir, phone, phone_keys, p.id)
    }

    fn other_device() {
        let format: u64 = std::env::var("FUWA_CHILD_FORMAT").unwrap().parse().unwrap();
        let parent_format: u64 = std::env::var("FUWA_PARENT_FORMAT").unwrap().parse().unwrap();
        crate::configure(crate::AppInfo {
            scheme: "fuwatest",
            slug: "fuwa-test",
            version: env!("CARGO_PKG_VERSION"),
            format,
            tcp_port: 47391,
            discovery_port: 47392,
        });
        assert_eq!(crate::app().format, format, "AppInfo.format is set before sync");
        let port: u16 = std::env::var("FUWA_CHILD_PORT").unwrap().parse().unwrap();
        let code = std::env::var("FUWA_CHILD_CODE").unwrap();
        let phone = tmp(&format!("fmt-child-{format}"));
        let phone_keys = keys(&phone).unwrap();
        let peer = pair(
            &phone.join("sync"),
            &phone_keys,
            &Target { host: "127.0.0.1".into(), port, code, key: String::new(), name: String::new(), kind: String::new() },
            "Pixel",
        )
        .unwrap();
        let line = match open(&phone.join("sync"), &phone_keys, &peer.id) {
            Ok((mut s, opened)) => {
                // Same format, or both sides speak compat (a different format still syncs, unknown fields kept).
                assert!(opened.compat || format == parent_format, "compat {opened:?}");
                assert_eq!(opened.data, "{\"pc\":1}");
                send_merged(&mut s, "{\"from\":\"same\"}").unwrap();
                finish(&phone.join("sync"), &phone.join("mine"), s, "{\"from\":\"same\"}", &[]).unwrap();
                "PAIRED\nDATA".to_string()
            }
            Err(e) => {
                assert_ne!(format, parent_format);
                let mut bits = e.split_whitespace();
                assert_eq!(bits.next(), Some(VERSION_ERR), "{e}");
                let _their_version = bits.next();
                let want = parent_format.to_string();
                assert_eq!(bits.next(), Some(want.as_str()), "{e}");
                assert_eq!(bits.next(), Some("0"), "{e}");
                format!("PAIRED\nNOTHING {e}")
            }
        };
        std::fs::write(std::env::var("FUWA_CHILD_RESULT").unwrap(), line).unwrap();
    }

    fn run_format_child(port: u16, code: &str, format: u64) -> String {
        let result = std::env::temp_dir().join(format!("fuwa-fmt-{format}-{}", std::process::id()));
        let _ = std::fs::remove_file(&result);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "p2p::tests::same_format_pairs_on_localhost_and_a_different_format_exchanges_nothing", "--quiet"])
            .env("FUWA_CHILD_FORMAT", format.to_string())
            .env("FUWA_CHILD_PORT", port.to_string())
            .env("FUWA_CHILD_CODE", code)
            .env("FUWA_CHILD_RESULT", &result)
            .env("FUWA_PARENT_FORMAT", crate::app().format.to_string())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        let body = std::fs::read_to_string(&result).unwrap_or_default();
        let _ = std::fs::remove_file(&result);
        assert!(
            out.status.success(),
            "format {format} device failed ({})\n{}{}",
            out.status,
            String::from_utf8_lossy(&out.stderr),
            body
        );
        body
    }

    #[test]
    fn same_format_pairs_on_localhost_and_a_different_format_exchanges_nothing() {
        if std::env::var_os("FUWA_CHILD_FORMAT").is_some() {
            other_device();
            return;
        }
        let (st, pc, _pcdir, port, pc_keys) = start("fmt", true);

        let offer = st.offer(&pc_keys).unwrap();
        let other = run_format_child(port, &offer.code, crate::app().format + 1);
        assert!(other.starts_with("PAIRED\nDATA"), "{other}");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(pc.applied.lock().unwrap().as_deref(), Some("{\"from\":\"same\"}"), "compat peers sync across formats");
        assert!(peers(&st.dir).iter().any(|p| p.host == "127.0.0.1"), "paired on localhost");

        let offer = st.offer(&pc_keys).unwrap();
        let same = run_format_child(port, &offer.code, crate::app().format);
        assert!(same.starts_with("PAIRED\nDATA"), "{same}");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(pc.applied.lock().unwrap().as_deref(), Some("{\"from\":\"same\"}"));
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_revoked_device_stays_gone_on_four_devices() {
        let lost = keys(&tmp("lost-key")).unwrap();
        let id = lost.id();
        let dirs: Vec<PathBuf> = (0..4).map(|i| tmp(&format!("revoke-{i}"))).collect();
        for d in &dirs {
            remember(d, Peer { id: id.clone(), name: "Lost phone".into(), key: hex(&lost.public), since: 1, ..Default::default() }).unwrap();
        }
        revoke(&dirs[0], &id).unwrap();
        let hello = with_intros(&dirs[0], json!({"t": "hello"}));
        for d in dirs.iter().skip(1) {
            take_introductions(d, "aaaaaaaa", "bbbbbbbb", "Desk", &hello);
            assert!(peers(d).iter().all(|p| p.id != id));
            assert!(is_revoked(d, &id));
        }
        // A later introduction, with a newer "since", still cannot bring it back.
        let again = json!({"t":"hello","peers":[{"id": id, "name": "Lost phone", "key": hex(&lost.public), "since": now_ms()}]});
        take_introductions(&dirs[1], "aaaaaaaa", "bbbbbbbb", "Desk", &again);
        assert!(peers(&dirs[1]).iter().all(|p| p.id != id));
        unrevoke(&dirs[1], &id);
        remember(&dirs[1], Peer { id: id.clone(), name: "Lost phone".into(), key: hex(&lost.public), since: now_ms(), ..Default::default() }).unwrap();
        assert!(peers(&dirs[1]).iter().any(|p| p.id == id));
    }

    #[test]
    fn a_delta_rebuilds_the_document_and_a_cut_off_file_resumes() {
        let dir = tmp("delta-unit");
        let sync = dir.join("sync");
        std::fs::create_dir_all(&sync).unwrap();
        let id = "ab".repeat(16);
        let base = r#"{"items":[{"id":"a","title":"A"}],"n":1}"#;
        write_base(&sync, &id, base).unwrap();
        let hash = base_fp(&sync, &id);
        let delta = format!(
            r#"{{"_delta":1,"_base":"{hash}","_fp":"abc","lists":{{"items":{{"put":[{{"id":"b","title":"B"}}],"del":[]}}}},"fields":{{}},"drop":[]}}"#
        );
        let full = expand_if_delta(&sync, &id, &delta).unwrap();
        let expect = canonical(&serde_json::json!({"_fp":"abc","items":[{"id":"a","title":"A"},{"id":"b","title":"B"}],"n":1}));
        assert_eq!(full, expect);
        // No compat flag: still not a reason to expand a plain document.
        assert_eq!(expand_if_delta(&sync, &id, r#"{"from":"same"}"#).unwrap(), r#"{"from":"same"}"#);

        let media = dir.join("mine");
        std::fs::create_dir_all(&media).unwrap();
        assert!(accept_part(&media, "img:a", "image/png", "", 0, 4, b"ab", None));
        assert_eq!(part_len(&media, "img:a"), 2);
        assert!(accept_part(&media, "img:a", "image/png", "", 2, 4, b"cd", None));
        assert_eq!(mine::get(&media, "img:a").unwrap(), b"abcd");
        assert!(canonical(&serde_json::json!({"n":1,"items":[{"title":"A","id":"a"}]})).contains("\"id\":\"a\""));
    }

    #[test]
    fn shared_device_keys_do_not_allow_cross_app_sync() {
        let mut peer = Peer { port: 47323, ..Peer::default() };
        assert_eq!(peer_port(&peer), crate::app().tcp_port);
        peer.port = 49001;
        assert_eq!(peer_port(&peer), 49001);
        peer.app_id = "fuwa-plan".into();
        assert_eq!(peer_port(&peer), crate::app().tcp_port);
        assert!(matches_app(&json!({"t": "data"})));
        assert!(!matches_app(&json!({"t": "data", "app": "fuwa-plan"})));
    }

    #[test]
    fn versions_are_noted_and_a_different_format_is_refused() {
        let (st, pc, _pcdir, phone, phone_keys, id) = paired("ver");
        let (_, mut wrong_app, _) = reach(&phone.join("sync"), &phone_keys, &id, b"SYNC", false).unwrap();
        wrong_app.send(&json!({"t": "hello", "app": "fuwa-plan", "compat": 1}), &[]).unwrap();
        let (reply, body) = wrong_app.recv().unwrap();
        assert_eq!(reply["msg"], WRONG_APP);
        assert!(body.is_empty() && reply.get("peers").is_none());
        let (mut s, _) = open(&phone.join("sync"), &phone_keys, &id).unwrap();
        send_merged(&mut s, "{}").unwrap();
        finish(&phone.join("sync"), &phone.join("mine"), s, "{}", &[]).unwrap();
        // Each side noted the other's version.
        let on_phone = &peers(&phone.join("sync"))[0];
        assert_eq!((on_phone.version.as_str(), on_phone.format, on_phone.apk), (crate::app().version, crate::app().format, false));
        std::thread::sleep(Duration::from_millis(100));
        let on_pc = &peers(&st.dir)[0];
        assert_eq!((on_pc.version.as_str(), on_pc.format), (crate::app().version, crate::app().format));

        // A phone with a newer data format: the PC sends nothing and says what it has.
        let (_, mut c, _) = reach(&phone.join("sync"), &phone_keys, &id, b"SYNC", false).unwrap();
        c.send(&json!({"t": "hello", "v": "9.0.0", "f": crate::app().format + 1}), &[]).unwrap();
        let (h, body) = c.recv().unwrap();
        assert_eq!(h.get("t").and_then(Value::as_str), Some("version"));
        assert!(body.is_empty(), "no data goes to a device with another format");
        std::thread::sleep(Duration::from_millis(100));
        let on_pc = &peers(&st.dir)[0];
        assert_eq!((on_pc.version.as_str(), on_pc.format), ("9.0.0", crate::app().format + 1));
        assert!(pc.applied.lock().unwrap().as_deref() == Some("{}"), "and nothing new was applied");

        // An old phone says nothing about its version: it counts as 0.1.0, format 1.
        assert_eq!(their_version(&json!({"t": "hello"})), ("0.1.0".to_string(), 1));
        assert_eq!(clean_name(Some("  Lily\u{202E}'s\nPC\u{200B} "), "PC"), "Lily 's PC");
        assert_eq!(clean_name(Some("\u{200B}\t"), "PC"), "PC");
        assert_eq!(clean_name(Some(&"x".repeat(99)), "PC").len(), 40);
        assert_eq!(their_skew(&json!({"now": now_ms() + 120_000})), 120);
        assert_eq!(their_skew(&json!({})), 0);
        assert!(version_newer("0.10.0", "0.9.3") && !version_newer("0.3.1", "0.3.1") && version_newer("1.0.0", "0.99.0"));
        assert_eq!(their_best(&json!({"best": {"v": "9.0.0", "by": "Pixel\u{202E} 8"}})), ("9.0.0".to_string(), "Pixel 8".to_string()));
        assert_eq!(their_best(&json!({"best": {"v": "9.0.0; rm", "by": "x"}})), (String::new(), String::new()));
        assert_eq!(their_best(&json!({"best": null})), (String::new(), String::new()));
        assert_eq!(their_version(&json!({"v": "1.0; rm -rf", "f": 3})), ("0.1.0".to_string(), 3));
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn the_phone_app_comes_over_in_pieces() {
        let (st, pc, pcdir, phone, phone_keys, id) = paired("upd");
        let out = phone.join("cache").join("updates").join("fuwa-focus.apk");
        // A PC without the phone app says so.
        assert!(get_update(&phone.join("sync"), &phone_keys, &id, &out, |_, _| {}).is_err());
        assert!(!out.exists());
        let apk: Vec<u8> = (0..2_500_000u32).map(|i| (i % 253) as u8).collect();
        let path = pcdir.join("app.apk");
        std::fs::write(&path, &apk).unwrap();
        *pc.app.lock().unwrap() = Some(path);
        let seen = Mutex::new(vec![]);
        let v = get_update(&phone.join("sync"), &phone_keys, &id, &out, |got, total| seen.lock().unwrap().push((got, total))).unwrap();
        assert_eq!(v, crate::app().version);
        assert_eq!(std::fs::read(&out).unwrap(), apk);
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen.first(), Some(&(0, apk.len() as u64)));
        assert_eq!(seen.last(), Some(&(apk.len() as u64, apk.len() as u64)));
        assert!(seen.len() >= 3, "progress along the way");
        // A stranger can't ask for it.
        let stranger = tmp("upd-stranger");
        let sk = keys(&stranger).unwrap();
        let mut p = peers(&phone.join("sync"))[0].clone();
        p.id = p.id.clone();
        remember(&stranger.join("sync"), p).unwrap();
        assert!(get_update(&stranger.join("sync"), &sk, &id, &stranger.join("x.apk"), |_, _| {}).is_err());
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_paired_device_can_hand_over_a_signed_windows_installer() {
        let _g = crate::release::lock();
        crate::release::clear_pubkey();
        let (st, _pc, _pcdir, phone, phone_keys, id) = paired("pcup");
        let err = get_setup(&phone.join("sync"), &phone_keys, &id, |_, _| {}).unwrap_err();
        assert!(err.contains("newer") || err.contains("signature") || err.contains("installer") || err.contains("key") || err.contains("missing"), "{err}");

        let version = crate::app().version;
        let exe = b"MZ-signed-setup";
        let name = crate::release::setup_name(crate::app().slug, version);
        let hash = {
            use sha2::Digest;
            let mut s = String::new();
            for b in Sha256::digest(exe) {
                s.push_str(&format!("{b:02x}"));
            }
            s
        };
        let sums = format!("{hash}  {name}\n");
        let (pub_text, sig) = crate::release::test_signature(&sums);
        crate::release::set_pubkey(&pub_text).unwrap();
        let incoming = st.dir.join("in.part");
        std::fs::write(&incoming, exe).unwrap();
        crate::release::accept_installer(&st.dir, version, &sums, &sig, &incoming, crate::release::VersionRule::ThisAppVersion).unwrap();
        assert!(crate::release::has_setup(&st.dir));

        // Same version as this build: the PC is not behind, so nothing is installed.
        let same = get_setup(&phone.join("sync"), &phone_keys, &id, |_, _| {}).unwrap_err();
        assert!(same.contains("newer"), "{same}");

        let saved = pull_setup(&phone.join("sync"), &phone_keys, &id, "0.0.1", |_, _| {}).unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), exe);

        let stranger = tmp("pcup-stranger");
        let sk = keys(&stranger).unwrap();
        let p = peers(&phone.join("sync"))[0].clone();
        remember(&stranger.join("sync"), p).unwrap();
        assert!(pull_setup(&stranger.join("sync"), &sk, &id, "0.0.1", |_, _| {}).is_err());

        std::fs::write(st.dir.join("releases").join(version).join(&name), b"tampered").unwrap();
        assert!(pull_setup(&phone.join("sync"), &phone_keys, &id, "0.0.1", |_, _| {}).is_err());
        crate::release::clear_pubkey();
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn two_phones_pair_and_either_can_start_a_sync() {
        // Both listen, as phones now do while the app is open.
        let (st_a, pa, adir, aport, a_keys) = start("mesh-a", true);
        let (st_b, pb, bdir, bport, b_keys) = start("mesh-b", true);
        let offer = st_a.offer(&a_keys).unwrap();
        let t = Target { host: "127.0.0.1".into(), port: aport, code: offer.code, key: String::new(), name: String::new(), kind: String::new() };
        let a_on_b = pair(&bdir.join("sync"), &b_keys, &t, "Pixel B").unwrap();
        assert_eq!(a_on_b.kind, MY_KIND, "each side says what it is");
        let mut b_on_a = peers(&st_a.dir).into_iter().find(|p| p.id == b_keys.id()).unwrap();
        assert_eq!((b_on_a.name.as_str(), b_on_a.kind.as_str()), ("Pixel B", MY_KIND));
        assert_ne!(b_on_a.port, 0, "B said where it listens, so A can reach it later");
        // (Tests run side by side and share the one listening port, so point A at B's exactly.)
        b_on_a.port = bport;
        remember(&st_a.dir, b_on_a.clone()).unwrap();

        // A starts a sync with B: the other way round from how they paired.
        let (mut s, opened) = open(&st_a.dir, &a_keys, &b_on_a.id).unwrap();
        assert_eq!(opened.data, "{\"pc\":1}");
        send_merged(&mut s, "{\"m\":1}").unwrap();
        finish(&st_a.dir, &adir.join("mine"), s, "{\"m\":1}", &[]).unwrap();
        assert_eq!(pb.applied.lock().unwrap().as_deref(), Some("{\"m\":1}"));

        // And B starts one with A, from what both saved.
        let mut a = peers(&bdir.join("sync")).into_iter().find(|p| p.id == a_keys.id()).unwrap();
        a.port = aport;
        remember(&bdir.join("sync"), a).unwrap();
        let (mut s, opened) = open(&bdir.join("sync"), &b_keys, &a_on_b.id).unwrap();
        assert_eq!(opened.base.as_deref(), Some("{\"m\":1}"));
        send_merged(&mut s, "{\"m\":2}").unwrap();
        finish(&bdir.join("sync"), &bdir.join("mine"), s, "{\"m\":2}", &[]).unwrap();
        assert_eq!(pa.applied.lock().unwrap().as_deref(), Some("{\"m\":2}"));

        // A phone's name can change after it starts listening (it comes from the page).
        st_b.set_name("Pixel 9\u{202E}");
        assert_eq!(st_b.name(), "Pixel 9");
        st_a.stop.store(true, Ordering::Relaxed);
        st_b.stop.store(true, Ordering::Relaxed);
    }

    /// Pair `who` (a listening test device) with `with` using a code `with` shows. Returns the peer `who` saved.
    fn pair_with(who: &(Arc<HostState>, Keys), with: &(Arc<HostState>, Keys, u16), name: &str) -> Peer {
        let offer = with.0.offer(&with.1).unwrap();
        let t = Target { host: "127.0.0.1".into(), port: with.2, code: offer.code, key: String::new(), name: String::new(), kind: String::new() };
        pair(&who.0.dir, &who.1, &t, name).unwrap()
    }

    /// Point `dir`'s saved copy of `id` at this machine and `port` (tests share one listening port, see above).
    fn aim(dir: &Path, id: &str, port: u16) {
        let mut p = peers(dir).into_iter().find(|p| p.id == id).unwrap();
        p.host = "127.0.0.1".into();
        p.port = port;
        remember(dir, p).unwrap();
    }

    fn sync_once(dir: &Path, k: &Keys, id: &str) -> Res<()> {
        let (mut s, _) = open(dir, k, id)?;
        send_merged(&mut s, "{}")?;
        finish(dir, &dir.join("mine"), s, "{}", &[]).map(|_| ())
    }

    #[test]
    fn pairing_with_one_device_introduces_the_others() {
        let (pc, _a, _ad, pc_port, pc_keys) = start("intro-pc", true);
        let (phone, _b, _bd, phone_port, phone_keys) = start("intro-phone", true);
        let (tab, _c, _cd, tab_port, tab_keys) = start("intro-tab", true);
        pc.set_name("Desk PC");
        let pc3 = (pc.clone(), keys(&_ad).unwrap(), pc_port);

        // The phone pairs with the PC, then the tablet does.
        pair_with(&(phone.clone(), keys(&_bd).unwrap()), &pc3, "Pixel");
        pair_with(&(tab.clone(), keys(&_cd).unwrap()), &pc3, "Tablet");

        // The tablet now knows the phone, through the PC, with the phone's real key.
        let ph = peers(&tab.dir).into_iter().find(|p| p.id == phone_keys.id()).expect("introduced at pairing");
        assert_eq!((ph.via.as_str(), ph.key.clone()), ("Desk PC", hex(&phone_keys.public)));
        // The phone doesn't yet: it hears at its next sync with the PC. Until then it turns the tablet away,
        // and the tablet says why instead of "Pair again".
        aim(&tab.dir, &phone_keys.id(), phone_port);
        let e = sync_once(&tab.dir, &tab_keys, &phone_keys.id()).unwrap_err();
        assert!(e.contains("doesn't know this device yet") && e.contains("Desk PC"), "{e}");

        aim(&phone.dir, &pc_keys.id(), pc_port);
        sync_once(&phone.dir, &phone_keys, &pc_keys.id()).unwrap();
        let t = peers(&phone.dir).into_iter().find(|p| p.id == tab_keys.id()).expect("introduced at sync");
        assert_eq!(t.via, "Desk PC");

        // Now the tablet and the phone sync with each other directly, either way round, with no code.
        sync_once(&tab.dir, &tab_keys, &phone_keys.id()).unwrap();
        aim(&phone.dir, &tab_keys.id(), tab_port);
        sync_once(&phone.dir, &phone_keys, &tab_keys.id()).unwrap();

        // Forgetting the phone on the tablet spreads: the PC drops it at the tablet's next sync...
        forget(&tab.dir, &phone_keys.id()).unwrap();
        aim(&tab.dir, &pc_keys.id(), pc_port);
        sync_once(&tab.dir, &tab_keys, &pc_keys.id()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(!peers(&pc.dir).iter().any(|p| p.id == phone_keys.id()), "the PC forgot it too");
        // ...and the phone can't sync with the PC any more, nor does the PC hand the phone back to the tablet.
        assert!(sync_once(&phone.dir, &phone_keys, &pc_keys.id()).is_err());
        sync_once(&tab.dir, &tab_keys, &pc_keys.id()).unwrap();
        assert!(!peers(&tab.dir).iter().any(|p| p.id == phone_keys.id()));

        // Pairing the phone again with a code is newer than the note, so it's back, and introduced again.
        std::thread::sleep(Duration::from_millis(5));
        pair_with(&(phone.clone(), keys(&_bd).unwrap()), &pc3, "Pixel");
        sync_once(&tab.dir, &tab_keys, &pc_keys.id()).unwrap();
        assert!(peers(&tab.dir).iter().any(|p| p.id == phone_keys.id()), "re-paired, so introduced again");
        for st in [pc, phone, tab] {
            st.stop.store(true, Ordering::Relaxed);
        }
    }

    #[test]
    fn introductions_that_lie_are_ignored() {
        let dir = tmp("intro-lies");
        let me = keys(&dir.join("me")).unwrap();
        let friend = keys(&dir.join("friend")).unwrap();
        let other = keys(&dir.join("other")).unwrap();
        remember(&dir, Peer { id: friend.id(), name: "PC".into(), key: hex(&friend.public), since: 5, ..Default::default() }).unwrap();
        let h = json!({"peers": [
            // An id that isn't the one its key gives: refused.
            {"id": friend.id(), "name": "x", "key": hex(&other.public)},
            {"id": "00112233aabbccdd", "name": "x", "key": hex(&other.public)},
            // This device itself, and a key that isn't a key: refused.
            {"id": me.id(), "name": "me", "key": hex(&me.public)},
            {"id": other.id(), "name": "x", "key": "zz"},
            // A real one, with a name that tries to hide text and a host on the internet.
            {"id": other.id(), "name": "Tab\u{202E}let", "key": hex(&other.public), "host": "8.8.8.8", "port": 9, "kind": "phone", "since": 7}
        ], "gone": [
            // Notes about this device or the sender are ignored; a note dated far ahead is pulled back to now.
            {"id": me.id(), "at": 1}, {"id": friend.id(), "at": u64::MAX}, {"id": "ffeeddccbbaa0099", "at": u64::MAX}
        ]});
        take_introductions(&dir, &me.id(), &friend.id(), "PC", &h);
        let list = peers(&dir);
        assert_eq!(list.len(), 2);
        let kept = list.iter().find(|p| p.id == friend.id()).expect("friend still listed");
        assert_eq!(kept.key, hex(&friend.public), "a known device's key never changes");
        let o = list.iter().find(|p| p.id == other.id()).expect("other peer kept");
        assert_eq!((o.id.clone(), o.name.as_str(), o.host.as_str(), o.via.as_str(), o.kind.as_str(), o.since), (other.id(), "Tab let", "", "PC", "phone", 7));
        let g = gone(&dir);
        assert_eq!(g.len(), 1);
        assert!(g[0].at <= now_ms() + 86_400_000);
    }

    #[test]
    fn peer_addresses_on_different_private_subnets_are_accepted() {
        use std::net::IpAddr;
        assert!(accepts_peer_ip(IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 50))));
        assert!(accepts_peer_ip(IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 12))));
        assert!(!accepts_peer_ip(IpAddr::V4(std::net::Ipv4Addr::new(8, 8, 8, 8))));
    }

    #[test]
    fn discovery_accepts_a_reply_to_the_second_socket() {
        let local = Ipv4Addr::LOCALHOST;
        let responder = UdpSocket::bind((local, 0)).unwrap();
        let port = responder.local_addr().unwrap().port();
        responder.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let thread = std::thread::spawn(move || {
            let mut buf = [0; 16];
            let (n, from) = responder.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], b"FUWA?1");
            for reply in ["FUWA!1 abc 47321 -", "FUWA!1 abc 0 pairing", "FUWA!1 abc 47321 pairing"] {
                responder.send_to(reply.as_bytes(), from).unwrap();
            }
        });
        let probes = vec![(Ipv4Addr::UNSPECIFIED, vec![]), (local, vec![local])];
        let found = query_discovery(probes, port, |_, pairing| pairing);
        thread.join().unwrap();
        assert_eq!(found, Some((local.to_string(), 47321, "abc".into())));
    }

    #[test]
    fn links_round_trip_and_bad_ones_are_refused() {
        let t = parse_link(&link("pair?h=192.168.1.20&p=47321&k=00112233445566778899aabbccddeeff&c=123456&n=Desk%20PC")).unwrap();
        assert_eq!((t.host.as_str(), t.port, t.code.as_str(), t.name.as_str()), ("192.168.1.20", 47321, "123456", "Desk PC"));
        assert_eq!(t.kind, "", "a PC's code");
        let t = parse_link(&link("pair?h=192.168.1.21&p=47321&c=123456&n=Pixel%208&t=phone")).unwrap();
        assert_eq!((t.kind.as_str(), t.name.as_str()), ("phone", "Pixel 8"), "another phone's code says so");
        // Not on the local network, or not a 6-digit code.
        assert!(parse_link(&link("pair?h=8.8.8.8&p=1&c=123456")).is_none());
        assert!(parse_link(&link("pair?h=10.0.0.2&p=1&c=12a456")).is_none());
        assert!(parse_link(&link("pair?h=evil.example&p=1&c=1")).is_none());
        assert!(parse_link("https://pair?h=1.2.3.4&p=1&c=1").is_none());
        assert!(parse_link(&link("pair?h=1.2.3.4&p=1&c=1&k=zz")).is_none());
    }

    #[test]
    fn pairs_syncs_and_swaps_files() {
        let (st, pc, pcdir, port, pc_keys) = start("ok", true);
        let offer = st.offer(&pc_keys).unwrap();
        assert!(offer.svg.contains("<svg"));
        // Use the exact endpoint a phone would scan, including the outgoing interface's address.
        let t = parse_link(&offer.link).expect("the generated QR must contain a local address");
        assert_eq!(t.port, port);
        assert_eq!(t.host, offer.host);
        UdpSocket::bind((t.host.as_str(), 0)).expect("the QR address must belong to this host");
        assert_eq!(t.name, "Test PC");
        let phone = tmp("ok-phone");
        let phone_keys = keys(&phone).unwrap();
        let peer = pair(&phone.join("sync"), &phone_keys, &t, "Pixel 8").unwrap();
        assert_eq!(peer.name, "Test PC");
        assert_eq!(peers(&st.dir).len(), 1);
        assert_eq!(peers(&st.dir)[0].name, "Pixel 8");
        // The code was used up.
        assert!(pair(&phone.join("sync"), &phone_keys, &t, "Again").is_err());

        // A picture on each side; both are used by the merged data.
        // Bigger than one encrypted piece, so it arrives in several.
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        mine::put(&phone.join("mine"), "img:u-a:open", "image/png", &big, None).unwrap();
        mine::put(&pcdir.join("mine"), "img:u-b:open", "image/webp", b"pc pic", None).unwrap();
        let p = peers(&phone.join("sync"))[0].clone();
        assert_eq!(p.host, t.host);
        let (mut s, opened) = open(&phone.join("sync"), &phone_keys, &p.id).unwrap();
        assert_eq!(opened.data, "{\"pc\":1}");
        assert!(opened.base.is_none(), "nothing shared yet");
        send_merged(&mut s, "{\"merged\":true}").unwrap();
        let n = finish(&phone.join("sync"), &phone.join("mine"), s, "{\"merged\":true}", &["img:u-a:open".into(), "img:u-b:open".into()]).unwrap();
        assert_eq!(n, 2);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(pc.applied.lock().unwrap().as_deref(), Some("{\"merged\":true}"));
        assert_eq!(mine::get(&phone.join("mine"), "img:u-b:open").unwrap(), b"pc pic");
        assert_eq!(mine::get(&pcdir.join("mine"), "img:u-a:open").unwrap(), big);
        assert_eq!(read_base(&phone.join("sync"), &p.id).as_deref(), Some("{\"merged\":true}"));
        assert_eq!(read_base(&st.dir, &phone_keys.id()).as_deref(), Some("{\"merged\":true}"));
        // The next sync starts from what both saved, and has no files left to swap.
        let (mut s, opened) = open(&phone.join("sync"), &phone_keys, &p.id).unwrap();
        assert_eq!(opened.base.as_deref(), Some("{\"merged\":true}"));
        send_merged(&mut s, "{\"merged\":2}").unwrap();
        let n = finish(&phone.join("sync"), &phone.join("mine"), s, "{\"merged\":2}", &["img:u-a:open".into(), "img:u-b:open".into()]).unwrap();
        assert_eq!(n, 0);
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_wrong_code_fails_and_three_misses_end_pairing() {
        let (st, _pc, _d, port, pc_keys) = start("wrong", true);
        let offer = st.offer(&pc_keys).unwrap();
        let phone = tmp("wrong-phone");
        let k = keys(&phone).unwrap();
        let bad = if offer.code == "000000" { "111111" } else { "000000" };
        for _ in 0..3 {
            let t = Target { host: "127.0.0.1".into(), port, code: bad.into(), key: String::new(), name: String::new(), kind: String::new() };
            assert_eq!(pair(&phone, &k, &t, "x").unwrap_err(), WRONG_CODE);
        }
        std::thread::sleep(Duration::from_millis(100));
        let t = Target { host: "127.0.0.1".into(), port, code: offer.code.clone(), key: String::new(), name: String::new(), kind: String::new() };
        assert_eq!(pair(&phone, &k, &t, "x").unwrap_err(), EXPIRED, "the right code no longer works after three misses");
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_pinned_key_that_differs_is_refused_and_strangers_cannot_sync() {
        let (st, _pc, _d, port, pc_keys) = start("pin", true);
        let offer = st.offer(&pc_keys).unwrap();
        let phone = tmp("pin-phone");
        let k = keys(&phone).unwrap();
        let t = Target { host: "127.0.0.1".into(), port, code: offer.code.clone(), key: "00".repeat(16), name: String::new(), kind: String::new() };
        assert!(pair(&phone, &k, &t, "x").is_err());
        // A device that never paired: the PC cuts it off.
        let stranger = tmp("stranger");
        let sk = keys(&stranger).unwrap();
        remember(&stranger, Peer { id: pc_keys.id(), name: "PC".into(), key: hex(&pc_keys.public), host: "127.0.0.1".into(), port, ..Default::default() }).unwrap();
        assert!(open(&stranger, &sk, &pc_keys.id()).is_err());
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn the_pc_saying_no_pairs_nothing() {
        let (st, _pc, _d, port, pc_keys) = start("no", false);
        let offer = st.offer(&pc_keys).unwrap();
        let phone = tmp("no-phone");
        let k = keys(&phone).unwrap();
        let t = Target { host: "127.0.0.1".into(), port, code: offer.code, key: String::new(), name: String::new(), kind: String::new() };
        assert!(pair(&phone, &k, &t, "x").is_err());
        assert!(peers(&st.dir).is_empty() && peers(&phone).is_empty());
        st.stop.store(true, Ordering::Relaxed);
    }

    #[test]
    fn peer_list_merges_duplicates_and_drops_stale() {
        let dir = tmp("peer-merge");
        let kp = keys(&dir.join("keys")).unwrap();
        let key = hex(&kp.public);
        let id = kp.id();
        let now = now_ms();
        let stale_ms = 30 * 86_400_000;
        let dupes = vec![
            Peer {
                id: id.clone(),
                name: "36020962".into(),
                key: key.clone(),
                last: 0,
                version: "0.1.0".into(),
                format: 1,
                ..Default::default()
            },
            Peer {
                id: "wrongid".into(),
                name: "Pixel 9a".into(),
                key: key.clone(),
                last: now - 2_000,
                version: "0.4.1".into(),
                format: 1,
                app_id: "fuwa-plan".into(),
                ..Default::default()
            },
            Peer {
                id: "gone".into(),
                name: "Ghost".into(),
                key: hex(&keys(&dir.join("ghost")).unwrap().public),
                last: now - stale_ms - 5,
                since: 1,
                ..Default::default()
            },
        ];
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("peers.json"), serde_json::to_vec_pretty(&dupes).unwrap()).unwrap();
        let list = peers(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);
        assert_eq!(list[0].version, "0.4.1");
        assert_eq!(list[0].name, "Pixel 9a");
    }

    #[test]
    fn display_name_falls_back_from_raw_ids() {
        let p = Peer { id: "aabbccddeeff0011".into(), name: "36020962".into(), ..Default::default() };
        assert_eq!(peer_display_name(&p), "Device 0011");
        let ok = Peer { id: "aabbccddeeff0011".into(), name: "Pixel 9a".into(), ..Default::default() };
        assert_eq!(peer_display_name(&ok), "Pixel 9a");
    }

    #[test]
    fn pairing_again_replaces_a_previously_synced_address() {
        let old = Peer { host: "10.0.0.2".into(), port: 47323, last: 100, ..Peer::default() };
        let fresh = Peer { host: "10.0.0.3".into(), port: 47331, since: 101, ..Peer::default() };
        for merged in [merge_peer(old.clone(), fresh.clone()), merge_peer(fresh, old)] {
            assert_eq!((merged.host.as_str(), merged.port, merged.last), ("10.0.0.3", 47331, 100));
        }
    }

    #[test]
    fn remember_replaces_an_old_entry_with_the_same_key() {
        let dir = tmp("peer-repair");
        let kp = keys(&dir.join("keys")).unwrap();
        let t = now_ms();
        let first = Peer { id: kp.id(), name: "Old name".into(), key: hex(&kp.public), last: t - 10_000, version: "0.1.0".into(), format: 1, ..Default::default() };
        remember(&dir, first).unwrap();
        let again = Peer {
            id: "notcanonical".into(),
            name: "Pixel 9a".into(),
            key: hex(&kp.public),
            last: t,
            version: "0.4.1".into(),
            format: 1,
            app_id: "fuwa-plan".into(),
            ..Default::default()
        };
        remember(&dir, again).unwrap();
        let list = peers(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, kp.id());
        assert_eq!(list[0].version, "0.4.1");
        assert_eq!(list[0].name, "Pixel 9a");
    }

    #[test]
    fn media_plan_sends_what_the_other_lacks_and_newest_wins() {
        let a = vec![MediaItem { key: "img:a".into(), kind: "".into(), hash: "1".into(), changed: 5 }, MediaItem { key: "img:c".into(), kind: "".into(), hash: "x".into(), changed: 9 }];
        let b = vec![MediaItem { key: "img:b".into(), kind: "".into(), hash: "2".into(), changed: 5 }, MediaItem { key: "img:c".into(), kind: "".into(), hash: "y".into(), changed: 3 }];
        let (send, fetch) = plan(&a, &b, &["img:a".into(), "img:b".into(), "img:c".into(), "img:z".into()]);
        assert_eq!(send, vec!["img:a".to_string(), "img:c".to_string()]);
        assert_eq!(fetch, vec!["img:b".to_string()]);
    }
}
