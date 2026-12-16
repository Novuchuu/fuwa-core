//! One quiet sync, then exit. No window, no notification, no server.
//!
//! While background sync is off, [`run`] returns without reading the app's files and without
//! opening a socket. While it is on, the pass talks only to devices this computer has already
//! paired, and only at an address on this network. If none of them can be reached and the encrypted
//! folder is on, it merges what that folder holds. The folder stays off until someone turns it on.
//! Each try is written to the sync history on this device. The notes are not synced and not uploaded.

use crate::p2p::{self, Peer};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The flag the app exe understands when `fuwa-syncd.exe` is not beside it.
pub const BACKGROUND_FLAG: &str = "--fuwa-background";

/// What the app's `src/bin/fuwa-syncd.rs` passes in. `lists` empty means every top-level array of
/// `{ id }` records is a list. Otherwise it is the same keys the page's merge uses.
pub struct SyncdConfig {
    /// App slug (`fuwa-plan`). Also the Windows startup value name.
    pub app_id: &'static str,
    /// The folder that holds `state.json` and `sync/`. None when this computer has no data folder yet.
    pub data_dir_resolver: fn() -> Option<PathBuf>,
    /// Top-level list keys. Empty: detect them.
    pub lists: &'static [&'static str],
}

/// One line in the sync history. The same shape the Sync page keeps. No document contents.
#[derive(serde::Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub at: u64,
    pub peer: String,
    pub kind: String,
    pub detail: String,
}

/// What one pass did. `skipped` is set when background sync is off, or there is no data folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub skipped: bool,
    pub synced: usize,
    pub away: bool,
    pub notes: Vec<Note>,
}

/// The command a startup entry would register. [`StartupPlan::Remove`] when background sync is off.
#[derive(Debug, Clone, PartialEq)]
pub enum StartupPlan {
    Remove,
    Register(String),
}

/// Run one pass and exit. 0 either way: a startup task should not look like a crash.
/// Does nothing when the shared folder is unknown.
pub fn run(config: SyncdConfig) -> i32 {
    if let Some(root) = crate::shared_folder() {
        let _ = run_in(&config, &root);
    }
    0
}

/// Same pass, against a chosen shared folder. Tests use this. Apps use [`run`].
pub fn run_in(config: &SyncdConfig, shared_root: &Path) -> Report {
    if !crate::share::background_enabled(shared_root) {
        return Report {
            skipped: true,
            synced: 0,
            away: false,
            notes: Vec::new(),
        };
    }
    let Some(data_dir) = (config.data_dir_resolver)() else {
        return Report {
            skipped: true,
            synced: 0,
            away: false,
            notes: Vec::new(),
        };
    };
    let sync_dir = data_dir.join("sync");
    let media_dir = data_dir.join(crate::mine::FOLDER);
    let _ = std::fs::create_dir_all(&sync_dir);
    let _ = crate::share::adopt_keys(&sync_dir, shared_root);
    let _ = crate::share::share_peers(&sync_dir, shared_root);

    let mut mine = match crate::state::read(&data_dir) {
        Ok(Some(text)) => parse_doc(&text).unwrap_or_else(|_| Value::Object(Default::default())),
        Ok(None) => Value::Object(Default::default()),
        Err(e) => {
            let notes = vec![log(&sync_dir, "", "fail", &explain(&e))];
            return Report {
                skipped: false,
                synced: 0,
                away: false,
                notes,
            };
        }
    };

    let keys = match p2p::keys(&sync_dir) {
        Ok(k) => k,
        Err(e) => {
            let notes = vec![log(&sync_dir, "", "fail", &explain(&e))];
            return Report {
                skipped: false,
                synced: 0,
                away: false,
                notes,
            };
        }
    };

    let peers: Vec<Peer> = p2p::peers(&sync_dir)
        .into_iter()
        .filter(|p| !p2p::is_revoked(&sync_dir, &p.id))
        .collect();
    let _tried = !peers.is_empty();
    let mut synced = 0usize;
    let _reach_failed = false;
    let mut notes = Vec::new();
    for peer in &peers {
        let name = clean_name(&peer.name);
        match sync_peer(
            &data_dir,
            &sync_dir,
            &media_dir,
            &keys,
            peer,
            &mut mine,
            config.lists,
        ) {
            Ok(()) => {
                synced += 1;
                notes.push(log(&sync_dir, &name, "ok", &format!("Synced with {name}.")));
            }
            Err(e) => {
                if reach_error(&e) {
                    // LAN reach failures no longer gate away-folder merge; kept for possible future notes.
                }
                notes.push(log(&sync_dir, &name, "fail", &explain(&e)));
            }
        }
    }

    let mut away = false;
    if crate::away::enabled(&sync_dir) {
        let my_id = keys.id();
        if let Ok(saved) = serde_json::to_string(&strip_fp(mine.clone())) {
            let _ = crate::away::publish_mine(&sync_dir, &my_id, saved.as_bytes());
        }
        match fold_away(&data_dir, &sync_dir, &keys, &mut mine, config.lists) {
            Ok(true) => {
                away = true;
                notes.push(log(&sync_dir, "folder", "ok", "Synced from the folder."));
            }
            Ok(false) => {}
            Err(e) => notes.push(log(&sync_dir, "folder", "fail", &explain(&e))),
        }
    }

    Report {
        skipped: false,
        synced,
        away,
        notes,
    }
}

/// Where a Tauri app keeps its data: the platform data folder plus the app identifier
/// (`app.fuwafocus`, `com.novuchuu.fuwaplan`).
pub fn app_data_dir(identifier: &str) -> Option<PathBuf> {
    let id = identifier.trim();
    if id.is_empty()
        || id.len() > 80
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return None;
    }
    crate::data_home().map(|d| d.join(id))
}

/// The file name next to the app exe. `fuwa-syncd.exe` on Windows.
pub fn helper_name() -> &'static str {
    if cfg!(windows) {
        "fuwa-syncd.exe"
    } else {
        "fuwa-syncd"
    }
}

/// `HKCU\...\Run` value for this app, so four apps do not replace one another's entry.
pub fn startup_value_name(app_id: &str) -> String {
    let clean: String = app_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(40)
        .collect();
    let clean = if clean.is_empty() {
        "app"
    } else {
        clean.as_str()
    };
    format!("fuwa-syncd-{clean}")
}

/// The startup command. Points at `fuwa-syncd` beside `app_exe` when that file is there.
/// Otherwise `"<app_exe>" --fuwa-background`. Empty of a command, [`StartupPlan::Remove`], when
/// background sync is off.
pub fn startup_plan(shared_root: &Path, app_exe: &Path) -> StartupPlan {
    if !crate::share::background_enabled(shared_root) {
        return StartupPlan::Remove;
    }
    let beside = app_exe
        .parent()
        .map(|d| d.join(helper_name()))
        .filter(|p| p.is_file());
    let line = if let Some(path) = beside {
        quote_path(&path)
    } else {
        format!("{} {BACKGROUND_FLAG}", quote_path(app_exe))
    };
    StartupPlan::Register(line)
}

/// Register or remove the Windows startup value. Off Windows this does not start a process; it
/// still reports the command that would be registered, or an empty string when the value comes off.
pub fn apply_windows_startup(
    shared_root: &Path,
    app_exe: &Path,
    app_id: &str,
) -> Result<String, String> {
    let name = startup_value_name(app_id);
    match startup_plan(shared_root, app_exe) {
        StartupPlan::Remove => {
            write_run_value(&name, None)?;
            Ok(String::new())
        }
        StartupPlan::Register(line) => {
            write_run_value(&name, Some(&line))?;
            Ok(line)
        }
    }
}

/// Notes the helper (and, if the app writes them here too, the page) kept for this app. Last 40.
pub fn read_history(sync_dir: &Path) -> Vec<Note> {
    let Ok(text) = std::fs::read_to_string(sync_dir.join("history.json")) else {
        return Vec::new();
    };
    let mut notes: Vec<Note> = serde_json::from_str::<Vec<Note>>(&text)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| note_ok(n))
        .collect();
    if notes.len() > 40 {
        notes.drain(0..notes.len() - 40);
    }
    notes
}

fn note_ok(n: &Note) -> bool {
    n.at > 0
        && !n.detail.is_empty()
        && n.detail.len() <= 160
        && matches!(n.kind.as_str(), "ok" | "fail" | "repair" | "mismatch")
}

fn log(sync_dir: &Path, peer: &str, kind: &str, detail: &str) -> Note {
    let detail: String = detail.chars().take(160).collect();
    let note = Note {
        at: now_ms().max(1),
        peer: clean_name(peer),
        kind: kind.to_string(),
        detail,
    };
    let mut all = read_history(sync_dir);
    all.push(note.clone());
    if all.len() > 40 {
        all.drain(0..all.len() - 40);
    }
    if let Ok(text) = serde_json::to_string(&all) {
        let _ = std::fs::create_dir_all(sync_dir);
        let _ = std::fs::write(sync_dir.join("history.json"), text);
    }
    note
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    let n = n.trim();
    if n.is_empty() {
        "your other device".into()
    } else {
        n.to_string()
    }
}

/// The same sentences as the Sync page. The document is never part of the line.
fn explain(message: &str) -> String {
    let m = message.to_lowercase();
    if m.starts_with("version") || m.contains("needs an update") || m.contains("update") {
        return "This device needs an update before it can sync.".into();
    }
    if m.contains("pair") || m.contains("doesn't know") || m.contains("does not know") {
        return "Pair again. This device is no longer trusted.".into();
    }
    if m.contains("wi-fi")
        || m.contains("wifi")
        || m.contains("reach")
        || m.contains("network")
        || m.contains("connect")
        || m.contains("timed out")
    {
        return "Different Wi-Fi, or the other app is closed.".into();
    }
    let line: String = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.trim();
    if line.is_empty() {
        "The sync didn't finish.".into()
    } else {
        line.chars().take(160).collect()
    }
}

fn reach_error(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("reach")
        || m.contains("wi-fi")
        || m.contains("wifi")
        || m.contains("hotspot")
        || m.contains("cable")
        || m.contains("local network")
        || m.contains("timed out")
}

fn quote_path(path: &Path) -> String {
    let s = path.display().to_string().replace('"', "");
    format!("\"{s}\"")
}

fn parse_doc(text: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(text)
        .map_err(|_| "The other device's data couldn't be read.".to_string())?;
    if !v.is_object() {
        return Err("The other device's data couldn't be read.".into());
    }
    Ok(strip_fp(v))
}

fn strip_fp(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("_fp");
    }
    v
}

fn fingerprint(doc: &Value) -> String {
    p2p::hex(&Sha256::digest(
        p2p::canonical(&strip_fp(doc.clone())).as_bytes(),
    ))
}

fn wire_text(doc: &Value) -> String {
    let mut c = strip_fp(doc.clone());
    let fp = fingerprint(&c);
    if let Some(o) = c.as_object_mut() {
        o.insert("_fp".into(), Value::String(fp));
    }
    p2p::canonical(&c)
}

fn save_doc(dir: &Path, doc: &Value) -> Result<(), String> {
    let text = serde_json::to_string(&strip_fp(doc.clone())).map_err(|e| e.to_string())?;
    crate::state::write(dir, &text)
}

fn media_keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) if crate::mine::valid_key(s) && !out.iter().any(|k| k == s) => {
            out.push(s.clone())
        }
        Value::Array(a) => {
            for x in a {
                media_keys(x, out);
            }
        }
        Value::Object(o) => {
            for x in o.values() {
                media_keys(x, out);
            }
        }
        _ => {}
    }
}

/// `p2p::open` refuses a public address before it connects. A remembered public host is skipped
/// and the search stays on this network.
fn sync_peer(
    data_dir: &Path,
    sync_dir: &Path,
    media_dir: &Path,
    keys: &p2p::Keys,
    peer: &Peer,
    mine: &mut Value,
    lists: &[&str],
) -> Result<(), String> {
    let (mut session, opened) = p2p::open(sync_dir, keys, &peer.id)?;
    let theirs = match parse_doc(&opened.data) {
        Ok(v) => v,
        Err(e) => {
            p2p::cancel(session);
            return Err(e);
        }
    };
    let base = opened.base.as_deref().and_then(|t| parse_doc(t).ok());
    let merged = crate::docmerge::merge_documents(base.as_ref(), mine, &theirs, lists);
    let wire = wire_text(&merged);
    if let Err(e) = p2p::send_merged(&mut session, &wire) {
        return Err(e);
    }
    save_doc(data_dir, &merged)?;
    let mut wanted = Vec::new();
    media_keys(&merged, &mut wanted);
    let _ = std::fs::create_dir_all(media_dir);
    p2p::finish(sync_dir, media_dir, session, &wire, &wanted)?;
    *mine = strip_fp(merged);
    Ok(())
}

fn fold_away(
    data_dir: &Path,
    sync_dir: &Path,
    keys: &p2p::Keys,
    mine: &mut Value,
    lists: &[&str],
) -> Result<bool, String> {
    let parts = crate::away::collect(sync_dir, &keys.id())?;
    if parts.is_empty() {
        return Ok(false);
    }
    let mut doc = mine.clone();
    let mut used = 0;
    for (_id, bytes) in parts {
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let Ok(theirs) = parse_doc(&text) else {
            continue;
        };
        doc = crate::docmerge::merge_documents(None, &doc, &theirs, lists);
        used += 1;
    }
    if used == 0 {
        return Ok(false);
    }
    save_doc(data_dir, &doc)?;
    let saved = serde_json::to_string(&strip_fp(doc.clone())).map_err(|e| e.to_string())?;
    let _ = crate::away::publish_mine(sync_dir, &keys.id(), saved.as_bytes());
    *mine = strip_fp(doc);
    Ok(true)
}

#[cfg(windows)]
fn write_run_value(name: &str, line: Option<&str>) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut cmd = std::process::Command::new("reg.exe");
    cmd.creation_flags(CREATE_NO_WINDOW);
    if let Some(line) = line {
        cmd.args(["add", RUN_KEY, "/v", name, "/t", "REG_SZ", "/d", line, "/f"]);
    } else {
        cmd.args(["delete", RUN_KEY, "/v", name, "/f"]);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if line.is_none() || out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim();
    if err.is_empty() {
        Err("Couldn't update the Windows startup entry.".into())
    } else {
        Err(err.chars().take(160).collect())
    }
}

#[cfg(not(windows))]
fn write_run_value(_name: &str, _line: Option<&str>) -> Result<(), String> {
    Ok(())
}

/// Default interval between Linux user-timer runs (matches Android inexact alarm).
pub const LINUX_DEFAULT_INTERVAL_SECS: u64 = 30 * 60;

/// Systemd user unit basename (`fuwa-syncd-<slug>`), shared with the Windows Run value name.
pub fn linux_unit_basename(app_id: &str) -> String {
    startup_value_name(app_id)
}

/// Contents of a `systemd --user` oneshot service that runs one `fuwa-syncd` pass.
pub fn linux_systemd_service_unit(syncd_exe: &Path, app_id: &str) -> String {
    let exec = quote_path(syncd_exe);
    format!(
        "[Unit]\nDescription=Fuwa quiet sync ({app_id})\n\n[Service]\nType=oneshot\nExecStart={exec}\n"
    )
}

/// Contents of a `systemd --user` timer that triggers [`linux_systemd_service_unit`].
pub fn linux_systemd_timer_unit(app_id: &str, interval_secs: u64) -> String {
    let unit = linux_unit_basename(app_id);
    let every = linux_systemd_interval(interval_secs);
    format!(
        "[Unit]\nDescription=Schedule Fuwa quiet sync ({app_id})\n\n[Timer]\nUnit={unit}.service\nOnBootSec=5min\nOnUnitActiveSec={every}\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
    )
}

fn linux_systemd_interval(secs: u64) -> String {
    if secs % 60 == 0 && secs / 60 >= 1 {
        format!("{}min", secs / 60)
    } else {
        format!("{secs}s")
    }
}

#[cfg(target_os = "linux")]
fn systemd_user_unit_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or_else(|| "No home folder.".to_string())?;
    Ok(PathBuf::from(home).join(".config/systemd/user"))
}

#[cfg(target_os = "linux")]
fn run_systemctl_user(args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        if err.is_empty() {
            Err("Couldn't update the systemd user timer.".into())
        } else {
            Err(err.chars().take(160).collect())
        }
    }
}

/// Install or remove the user timer for `fuwa-syncd`. When background sync is off (`pairing/background.json`
/// `{"on":false}` or peers missing), units are removed and the timer is stopped.
#[cfg(target_os = "linux")]
pub fn apply_linux_systemd_user(
    shared_root: &Path,
    syncd_exe: &Path,
    app_id: &str,
    interval_secs: u64,
) -> Result<(), String> {
    let dir = systemd_user_unit_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let base = linux_unit_basename(app_id);
    let service_path = dir.join(format!("{base}.service"));
    let timer_path = dir.join(format!("{base}.timer"));
    if !crate::share::background_enabled(shared_root) {
        let _ = run_systemctl_user(&["disable", "--now", &format!("{base}.timer")]);
        let _ = std::fs::remove_file(&service_path);
        let _ = std::fs::remove_file(&timer_path);
        let _ = run_systemctl_user(&["daemon-reload"]);
        return Ok(());
    }
    std::fs::write(
        &service_path,
        linux_systemd_service_unit(syncd_exe, app_id),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        &timer_path,
        linux_systemd_timer_unit(app_id, interval_secs),
    )
    .map_err(|e| e.to_string())?;
    run_systemctl_user(&["daemon-reload"])?;
    run_systemctl_user(&["enable", "--now", &format!("{base}.timer")])
}

#[cfg(not(target_os = "linux"))]
pub fn apply_linux_systemd_user(
    _shared_root: &Path,
    _syncd_exe: &Path,
    _app_id: &str,
    _interval_secs: u64,
) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::{Arc, Mutex};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fuwa-syncd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    thread_local! {
        static DATA: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
        static CALLED: Cell<bool> = const { Cell::new(false) };
    }

    fn resolver() -> Option<PathBuf> {
        CALLED.with(|c| c.set(true));
        DATA.with(|d| d.borrow().clone())
    }

    fn cfg() -> SyncdConfig {
        SyncdConfig {
            app_id: "fuwa-plan",
            data_dir_resolver: resolver,
            lists: &[],
        }
    }

    struct MemHost {
        data: Mutex<String>,
        got: Mutex<String>,
    }

    impl p2p::Host for MemHost {
        fn pair_request(&self, _: &str, _: &str) -> bool {
            false
        }
        fn begin(&self, _: &str) -> Option<String> {
            Some(self.data.lock().unwrap().clone())
        }
        fn merged(&self, _: &str, data: String) -> bool {
            *self.got.lock().unwrap() = data;
            true
        }
        fn done(&self, _: &str, _: bool, _: usize) {}
    }

    #[test]
    fn it_exits_at_once_when_background_sync_is_off() {
        let root = tmp("off-root");
        let data = tmp("off-data");
        std::fs::write(
            data.join("state.json"),
            r#"{"items":[{"id":"a","title":"SECRET-OFF"}]}"#,
        )
        .unwrap();
        DATA.with(|d| *d.borrow_mut() = Some(data.clone()));
        CALLED.with(|c| c.set(false));
        let report = run_in(&cfg(), &root);
        assert!(report.skipped);
        assert!(report.notes.is_empty());
        assert!(!CALLED.with(|c| c.get()));
        assert!(!root.join("pairing").join("inbox").join("wake").exists());
        assert!(!data.join("sync").join("history.json").exists());
        assert!(
            std::fs::read_to_string(data.join("state.json"))
                .unwrap()
                .contains("SECRET-OFF")
        );
        assert!(
            apply_windows_startup(&root, Path::new("C:\\Fuwa\\Fuwa Plan.exe"), "fuwa-plan")
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            startup_plan(&root, Path::new("C:\\Fuwa\\Fuwa Plan.exe")),
            StartupPlan::Remove
        ));
    }

    #[test]
    fn linux_systemd_units_name_the_app_and_use_the_sidecar() {
        let syncd = Path::new("/opt/fuwa/bin/fuwa-syncd");
        let svc = linux_systemd_service_unit(syncd, "fuwa-note");
        assert!(svc.contains("ExecStart=\"/opt/fuwa/bin/fuwa-syncd\""));
        assert!(svc.contains("fuwa-note"));
        let timer = linux_systemd_timer_unit("fuwa-note", LINUX_DEFAULT_INTERVAL_SECS);
        assert!(timer.contains("Unit=fuwa-syncd-fuwa-note.service"));
        assert!(timer.contains("OnUnitActiveSec=30min"));
        assert_eq!(linux_unit_basename("fuwa plan!"), "fuwa-syncd-fuwaplan");
    }

    #[test]
    fn the_startup_task_points_at_fuwa_syncd_and_falls_back_to_the_app() {
        let root = tmp("start-root");
        crate::share::set_background(&root, true).unwrap();
        let dir = tmp("start-app").join("Program Files");
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("Fuwa Plan.exe");
        std::fs::write(&app, b"app").unwrap();
        let fallback = apply_windows_startup(&root, &app, "fuwa-plan").unwrap();
        assert!(fallback.ends_with(&format!("Fuwa Plan.exe\" {BACKGROUND_FLAG}")));
        assert!(!fallback.contains(&format!("/{}/", helper_name().trim_end_matches(".exe"))));
        assert_eq!(startup_value_name("fuwa-plan"), "fuwa-syncd-fuwa-plan");
        assert_eq!(startup_value_name("fuwa note!"), "fuwa-syncd-fuwanote");

        let helper = dir.join(helper_name());
        std::fs::write(&helper, b"syncd").unwrap();
        let line = apply_windows_startup(&root, &app, "fuwa-plan").unwrap();
        assert_eq!(line, format!("\"{}\"", helper.display()));
        assert!(!line.contains(BACKGROUND_FLAG));

        crate::share::set_background(&root, false).unwrap();
        assert!(
            apply_windows_startup(&root, &app, "fuwa-plan")
                .unwrap()
                .is_empty()
        );
        assert!(matches!(startup_plan(&root, &app), StartupPlan::Remove));
    }

    #[test]
    fn the_away_folder_merges_only_while_it_is_on_and_the_note_has_no_document() {
        let root = tmp("away-root");
        crate::share::set_background(&root, true).unwrap();
        let data = tmp("away-data");
        let sync = data.join("sync");
        std::fs::create_dir_all(&sync).unwrap();
        std::fs::write(
            data.join("state.json"),
            r#"{"items":[{"id":"a","title":"from-desk","mod":1}]}"#,
        )
        .unwrap();
        let folder = tmp("away-folder");
        // A file sitting in a folder does nothing while the switch is off.
        std::fs::write(folder.join("fuwa-bbbbbbbbbbbbbbbb.bin"), b"ciphertext").unwrap();
        DATA.with(|d| *d.borrow_mut() = Some(data.clone()));
        let idle = run_in(&cfg(), &root);
        assert!(!idle.away);
        assert!(idle.notes.is_empty());
        assert!(
            std::fs::read_to_string(data.join("state.json"))
                .unwrap()
                .contains("from-desk")
        );
        assert!(
            !std::fs::read_to_string(data.join("state.json"))
                .unwrap()
                .contains("from-phone")
        );

        crate::away::set_folder(&sync, Some(folder.to_str().unwrap())).unwrap();
        let other = tmp("away-other");
        crate::away::set_folder(&other, Some(folder.to_str().unwrap())).unwrap();
        std::fs::copy(sync.join("away.key"), other.join("away.key")).unwrap();
        let other_id = p2p::keys(&other).unwrap().id();
        crate::away::publish(
            &other,
            &other_id,
            br#"{"items":[{"id":"b","title":"from-phone-SECRET","mod":2}]}"#,
        )
        .unwrap();
        let report = run_in(&cfg(), &root);
        assert!(report.away);
        let saved = std::fs::read_to_string(data.join("state.json")).unwrap();
        assert!(saved.contains("from-desk"));
        assert!(saved.contains("from-phone-SECRET"));
        let history = std::fs::read_to_string(sync.join("history.json")).unwrap();
        assert!(history.contains("Synced from the folder."));
        assert!(!history.contains("from-phone-SECRET"));
        assert!(!history.contains("from-desk"));
        let sub = crate::away::app_subdir_name();
        let sealed = std::fs::read(
            folder
                .join(sub)
                .join(format!("fuwa-{}.bin", p2p::keys(&sync).unwrap().id())),
        )
        .unwrap();
        let text = String::from_utf8_lossy(&sealed);
        assert!(!text.contains("from-phone-SECRET"));
        assert!(sealed.starts_with(b"FUWA1"));
    }

    #[test]
    fn a_revoked_device_is_not_contacted_and_a_paired_one_on_this_machine_is() {
        let root = tmp("lan-root");
        crate::share::set_background(&root, true).unwrap();
        let data = tmp("lan-data");
        let sync = data.join("sync");
        std::fs::create_dir_all(&sync).unwrap();
        std::fs::write(
            data.join("state.json"),
            r#"{"items":[{"id":"a","title":"desk-copy","mod":1}]}"#,
        )
        .unwrap();
        let mine_keys = p2p::keys(&sync).unwrap();

        let stranger_dir = tmp("lan-stranger");
        let stranger = p2p::keys(&stranger_dir).unwrap();
        p2p::remember(
            &sync,
            Peer {
                id: stranger.id(),
                name: "Lost".into(),
                key: p2p::hex(&stranger.public),
                host: "8.8.8.8".into(),
                port: 9,
                since: 1,
                ..Peer::default()
            },
        )
        .unwrap();
        p2p::revoke(&sync, &stranger.id()).unwrap();
        DATA.with(|d| *d.borrow_mut() = Some(data.clone()));
        let skipped = run_in(&cfg(), &root);
        assert_eq!(skipped.synced, 0);
        assert!(skipped.notes.is_empty());
        assert!(
            std::fs::read_to_string(data.join("state.json"))
                .unwrap()
                .contains("desk-copy")
        );

        let host_dir = tmp("lan-host");
        let host_media = tmp("lan-host-media");
        let host_keys = p2p::keys(&host_dir).unwrap();
        let host_id = host_keys.id();
        let host_pub = p2p::hex(&host_keys.public);
        p2p::remember(
            &host_dir,
            Peer {
                id: mine_keys.id(),
                name: "Desk".into(),
                key: p2p::hex(&mine_keys.public),
                since: 1,
                ..Peer::default()
            },
        )
        .unwrap();
        let ui = Arc::new(MemHost {
            data: Mutex::new(r#"{"items":[{"id":"a","title":"phone-SECRET","mod":4}]}"#.into()),
            got: Mutex::new(String::new()),
        });
        let state = p2p::host_state(host_dir, host_media, "Phone".into());
        let port = p2p::listen(state.clone(), ui.clone(), host_keys, 0).unwrap();
        let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let mut ready = false;
        for _ in 0..50 {
            if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(50))
                .is_ok()
            {
                ready = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(ready, "the paired device did not listen");
        p2p::remember(
            &sync,
            Peer {
                id: host_id,
                name: "Phone".into(),
                key: host_pub,
                host: "127.0.0.1".into(),
                port,
                since: 2,
                ..Peer::default()
            },
        )
        .unwrap();
        let report = run_in(&cfg(), &root);
        state.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(report.synced, 1, "{:?}", report.notes);
        let saved = std::fs::read_to_string(data.join("state.json")).unwrap();
        assert!(saved.contains("phone-SECRET"));
        let history = std::fs::read_to_string(sync.join("history.json")).unwrap();
        assert!(history.contains("Synced with Phone."));
        assert!(!history.contains("phone-SECRET"));
        assert!(!history.contains("desk-copy"));
        let got = ui.got.lock().unwrap().clone();
        assert!(got.contains("phone-SECRET"));
        assert!(!got.contains("8.8.8.8"));
    }
}
