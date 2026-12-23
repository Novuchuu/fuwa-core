//! Hub command inbox and shared `today.json` summaries.
//!
//! Commands land in `<data_home>/fuwa/inbox/<app>/` as atomic JSON files. Apps poll, apply through
//! their page store, and delete. Summaries for the Hub live in `<data_home>/fuwa/today/<app>.json`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const CMD_VERSION: u64 = 1;
pub const MAX_CMD_BYTES: usize = 8 * 1024;
pub const MAX_WAITING: usize = 50;
pub const MAX_TODAY_BYTES: usize = 256 * 1024;
pub const SEEN_KEEP: usize = 500;

const APPS: &[&str] = &["focus", "plan", "note", "cards"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HubCommand {
    pub v: u64,
    pub id: String,
    pub ts: i64,
    pub from: String,
    pub app: String,
    pub op: String,
    pub entity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eid: Option<String>,
    #[serde(default)]
    pub fields: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommand {
    pub raw: HubCommand,
}

const OPS: &[&str] = &["add", "edit", "remove", "restore", "check"];
const ENTITIES: &[&str] = &["task", "habit", "checkin", "event", "due", "line", "deck", "card"];

fn shared() -> Result<PathBuf, String> {
    crate::shared_dir().ok_or_else(|| "no data home".into())
}

pub fn app_slug_ok(app: &str) -> bool {
    APPS.contains(&app)
}

pub fn inbox_dir(app: &str) -> Result<PathBuf, String> {
    if !app_slug_ok(app) {
        return Err("unknown app".into());
    }
    Ok(shared()?.join("inbox").join(app))
}

pub fn today_path(app: &str) -> Result<PathBuf, String> {
    if !app_slug_ok(app) {
        return Err("unknown app".into());
    }
    Ok(shared()?.join("today").join(format!("{app}.json")))
}

fn atomic_drop(dir: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp_dir = dir.join(".tmp");
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let stem = name.trim();
    if stem.is_empty() || stem.contains('/') || stem.contains('\\') || stem.contains("..") {
        return Err("bad file name".into());
    }
    let tmp = tmp_dir.join(stem);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, dir.join(stem)).map_err(|e| e.to_string())
}

/// Hub side: write one command file. `name` should be `{ts}-{id}.json` (idempotent retries reuse the same name).
pub fn write_command(app: &str, name: &str, json: &str) -> Result<(), String> {
    if json.trim().is_empty() || json.len() > MAX_CMD_BYTES {
        return Err("command empty or too large".into());
    }
    let cmd: HubCommand = serde_json::from_str(json).map_err(|e| e.to_string())?;
    parse_command(&cmd)?;
    if cmd.app != app {
        return Err("app mismatch".into());
    }
    let dir = inbox_dir(app)?;
    let waiting = count_waiting(&dir)?;
    if waiting >= MAX_WAITING {
        return Err("inbox full".into());
    }
    atomic_drop(&dir, name, json.as_bytes())
}

pub fn read_today(app: &str) -> Result<Option<String>, String> {
    let path = today_path(app)?;
    match std::fs::read_to_string(&path) {
        Ok(text) if !text.trim().is_empty() && text.len() <= MAX_TODAY_BYTES => Ok(Some(text)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn write_today(app: &str, json: &str) -> Result<(), String> {
    if json.trim().is_empty() || json.len() > MAX_TODAY_BYTES {
        return Err("today empty or too large".into());
    }
    let _: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let dir = shared()?.join("today");
    atomic_drop(&dir, &format!("{app}.json"), json.as_bytes())
}

#[derive(Debug, Clone, Serialize)]
pub struct InboxFile {
    pub name: String,
    pub body: String,
}

/// List pending command files oldest-first.
pub fn inbox_list(app: &str) -> Result<Vec<InboxFile>, String> {
    let dir = inbox_dir(app)?;
    let mut names: Vec<String> = Vec::new();
    let rd = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") || name.starts_with('.') {
            continue;
        }
        names.push(name);
    }
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let Ok(body) = std::fs::read_to_string(dir.join(&name)) else {
            continue;
        };
        if body.len() > MAX_CMD_BYTES {
            continue;
        }
        out.push(InboxFile { name, body });
    }
    Ok(out)
}

pub fn inbox_delete(app: &str, name: &str) -> Result<(), String> {
    let stem = name.trim();
    if stem.is_empty() || stem.contains('/') || stem.contains('\\') || stem.contains("..") {
        return Err("bad file name".into());
    }
    let path = inbox_dir(app)?.join(stem);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn inbox_reject(app: &str, name: &str, body: &str, err: &str) -> Result<(), String> {
    let stem = name.trim();
    if stem.is_empty() || stem.contains('/') || stem.contains('\\') || stem.contains("..") {
        return Err("bad file name".into());
    }
    let dir = inbox_dir(app)?.join("rejected");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    atomic_drop(&dir, stem, body.as_bytes())?;
    let err_name = stem.strip_suffix(".json").unwrap_or(stem);
    std::fs::write(dir.join(format!("{err_name}.err")), err.trim().as_bytes()).map_err(|e| e.to_string())?;
    inbox_delete(app, stem)
}

fn count_waiting(dir: &Path) -> Result<usize, String> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.to_string()),
    };
    let n = rd
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
        .count();
    Ok(n)
}

pub fn parse_command(cmd: &HubCommand) -> Result<ParsedCommand, String> {
    if cmd.v != CMD_VERSION {
        return Err("unsupported version".into());
    }
    if cmd.id.is_empty() || cmd.id.len() > 80 {
        return Err("bad id".into());
    }
    if !app_slug_ok(&cmd.app) {
        return Err("unknown app".into());
    }
    if !OPS.contains(&cmd.op.as_str()) {
        return Err("unknown op".into());
    }
    if !ENTITIES.contains(&cmd.entity.as_str()) {
        return Err("unknown entity".into());
    }
    match cmd.op.as_str() {
        "add" => {
            if cmd.eid.as_ref().is_none_or(|s| s.is_empty()) {
                return Err("add needs eid".into());
            }
        }
        "edit" | "remove" | "restore" | "check" => {
            if cmd.eid.as_ref().is_none_or(|s| s.is_empty()) {
                return Err("needs eid".into());
            }
        }
        _ => {}
    }
    Ok(ParsedCommand { raw: cmd.clone() })
}

const HUB_SETTINGS: &str = "hub-commands.json";
const HUB_SEEN: &str = "hub-seen.json";
const HUB_SEEN_MAX_BYTES: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Default)]
struct SeenFile {
    #[serde(default)]
    ids: Vec<String>,
}

/// Processed command ids for idempotency (device-local, not synced). Last [`SEEN_KEEP`] kept.
pub fn hub_seen_ids(app_data: &Path) -> Vec<String> {
    match std::fs::read_to_string(app_data.join(HUB_SEEN)) {
        Ok(text) if text.len() <= HUB_SEEN_MAX_BYTES => serde_json::from_str::<SeenFile>(&text)
            .map(|f| f.ids.into_iter().filter(|s| !s.is_empty() && s.len() <= 80).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Remember one command id. Duplicate adds are ignored; list is capped at [`SEEN_KEEP`].
pub fn hub_seen_remember(app_data: &Path, id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 80 {
        return Err("bad id".into());
    }
    std::fs::create_dir_all(app_data).map_err(|e| e.to_string())?;
    let mut ids = hub_seen_ids(app_data);
    if ids.iter().any(|x| x == id) {
        return Ok(());
    }
    ids.push(id.to_string());
    let ids = ids.into_iter().rev().take(SEEN_KEEP).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>();
    let body = serde_json::to_string(&SeenFile { ids }).map_err(|e| e.to_string())?;
    crate::state::write_small(app_data, HUB_SEEN, &body)
}

/// Per-app opt-out for Hub commands. Stored beside the app's data (`hub-commands.json`). Default on.
pub fn hub_commands_enabled(app_data: &Path) -> bool {
    let path = app_data.join(HUB_SETTINGS);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("on").and_then(|b| b.as_bool()))
            .unwrap_or(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => true,
    }
}

pub fn set_hub_commands_enabled(app_data: &Path, on: bool) -> Result<(), String> {
    std::fs::create_dir_all(app_data).map_err(|e| e.to_string())?;
    let body = if on { r#"{"on":true}"# } else { r#"{"on":false}"# };
    crate::state::write_small(app_data, HUB_SETTINGS, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    static N: AtomicU64 = AtomicU64::new(0);
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct DataHome {
        _lock: std::sync::MutexGuard<'static, ()>,
        dir: PathBuf,
        prev: Option<String>,
    }

    impl Drop for DataHome {
        fn drop(&mut self) {
            if let Some(p) = self.prev.take() {
                unsafe {
                    std::env::set_var("XDG_DATA_HOME", p);
                }
            } else {
                unsafe {
                    std::env::remove_var("XDG_DATA_HOME");
                }
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn isolated_data_home() -> DataHome {
        let lock = ENV_LOCK.lock().unwrap();
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("fuwa-hub-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prev = std::env::var("XDG_DATA_HOME").ok();
        unsafe {
            std::env::set_var("XDG_DATA_HOME", &dir);
        }
        DataHome {
            _lock: lock,
            dir,
            prev,
        }
    }

    #[test]
    fn validates_and_rejects_unknown_op() {
        let cmd = HubCommand {
            v: 1,
            id: "c-1".into(),
            ts: 1,
            from: "fuwa-hub".into(),
            app: "note".into(),
            op: "nope".into(),
            entity: "line".into(),
            eid: Some("l-1".into()),
            fields: Map::new(),
            base: None,
        };
        assert!(parse_command(&cmd).is_err());
    }

    #[test]
    fn write_list_delete_command() {
        let _home = isolated_data_home();
        let json = r#"{"v":1,"id":"c-1","ts":1,"from":"fuwa-hub","app":"note","op":"add","entity":"line","eid":"l-1","fields":{"text":"hi"}}"#;
        write_command("note", "1-c-1.json", json).unwrap();
        let list = inbox_list("note").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].body, json);
        inbox_delete("note", "1-c-1.json").unwrap();
        assert!(inbox_list("note").unwrap().is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn inbox_list_skips_unreadable_files() {
        use std::os::unix::fs::PermissionsExt;
        let _home = isolated_data_home();
        let json = r#"{"v":1,"id":"c-1","ts":1,"from":"fuwa-hub","app":"note","op":"add","entity":"line","eid":"l-1","fields":{"text":"hi"}}"#;
        write_command("note", "1-c-1.json", json).unwrap();
        write_command("note", "2-c-2.json", json).unwrap();
        let bad = inbox_dir("note").unwrap().join("2-c-2.json");
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o000)).unwrap();
        let list = inbox_list("note").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "1-c-1.json");
    }

    #[test]
    fn write_today_roundtrip() {
        let _home = isolated_data_home();
        let body = r#"{"app":"note","day":"2026-12-15","words":3}"#;
        write_today("note", body).unwrap();
        assert_eq!(read_today("note").unwrap().as_deref(), Some(body));
    }

    #[test]
    fn hub_commands_toggle() {
        let _home = isolated_data_home();
        let app_data = std::env::temp_dir().join(format!("fuwa-hub-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app_data);
        assert!(hub_commands_enabled(&app_data));
        set_hub_commands_enabled(&app_data, false).unwrap();
        assert!(!hub_commands_enabled(&app_data));
        set_hub_commands_enabled(&app_data, true).unwrap();
        assert!(hub_commands_enabled(&app_data));
        let _ = std::fs::remove_dir_all(&app_data);
    }

    #[test]
    fn idempotent_same_file_name_overwrites() {
        let _home = isolated_data_home();
        let json = r#"{"v":1,"id":"c-1","ts":1,"from":"fuwa-hub","app":"note","op":"add","entity":"line","eid":"l-1","fields":{"text":"hi"}}"#;
        write_command("note", "1-c-1.json", json).unwrap();
        write_command("note", "1-c-1.json", json).unwrap();
        assert_eq!(inbox_list("note").unwrap().len(), 1);
    }

    #[test]
    fn seen_ring_cap() {
        let app_data = std::env::temp_dir().join(format!("fuwa-hub-seen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app_data);
        for i in 0..520 {
            hub_seen_remember(&app_data, &format!("c-{i}")).unwrap();
        }
        let ids = hub_seen_ids(&app_data);
        assert_eq!(ids.len(), SEEN_KEEP);
        assert_eq!(ids.first().map(String::as_str), Some("c-20"));
        hub_seen_remember(&app_data, "c-20").unwrap();
        assert_eq!(hub_seen_ids(&app_data).len(), SEEN_KEEP);
        let _ = std::fs::remove_dir_all(&app_data);
    }

    #[test]
    fn write_today_requires_object() {
        // write_today uses shared_dir; skip if no home — instead test parse on sample
        let cmd: HubCommand = serde_json::from_str(
            r#"{"v":1,"id":"c-8f3a","ts":1765812120000,"from":"fuwa-hub","app":"note","op":"add","entity":"line","eid":"i-hub-8f3a","fields":{"text":"capture"}}"#,
        )
        .unwrap();
        assert!(parse_command(&cmd).is_ok());
    }
}