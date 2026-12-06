//! Experimental local MCP server, so an AI app on this computer can read Fuwa data.
//!
//! Off unless the person turns it on. It listens on 127.0.0.1 only, asks for the per-install token,
//! and never opens a connection of its own. Writes are not tools. Android does not start it.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PORTS: std::ops::Range<u16> = 47380..47390;
const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 256 * 1024;
const LOG_KEEP: usize = 200;

struct Tool {
    app: &'static str,
    name: &'static str,
    label: &'static str,
    about: &'static str,
}

const TOOLS: &[Tool] = &[
    Tool {
        app: "plan",
        name: "plan_today",
        label: "Today's plan",
        about: "Events, shifts and things due today in Fuwa Plan. Read only.",
    },
    Tool {
        app: "plan",
        name: "plan_week",
        label: "This week",
        about: "Fuwa Plan items in the current week. Read only.",
    },
    Tool {
        app: "plan",
        name: "due_dates",
        label: "Due dates",
        about: "Things due in Fuwa Plan, overdue first. Read only.",
    },
    Tool {
        app: "cards",
        name: "cards_due",
        label: "Cards due",
        about: "Fuwa Cards that are new, or whose latest review was Again. Read only. The app's full schedule stays in Fuwa Cards.",
    },
    Tool {
        app: "cards",
        name: "deck_list",
        label: "Decks",
        about: "Fuwa Cards decks and how many cards each has. Read only.",
    },
    Tool {
        app: "focus",
        name: "focus_stats",
        label: "Focus stats",
        about: "Minutes and sessions in Fuwa Focus today and over the last 7 days. Read only.",
    },
    Tool {
        app: "focus",
        name: "habits",
        label: "Habits",
        about: "Fuwa Focus habits still in use, with this week's progress. Read only.",
    },
    Tool {
        app: "note",
        name: "note_today",
        label: "Today's note",
        about: "Today's lines in Fuwa Note. Read only.",
    },
    Tool {
        app: "note",
        name: "note_search",
        label: "Search notes",
        about: "Lines in Fuwa Note that contain the words asked for. Read only.",
    },
];

const APP_ORDER: &[(&str, &str, &str)] = &[
    ("plan", "Fuwa Plan", "com.novuchuu.fuwaplan"),
    ("cards", "Fuwa Cards", "app.fuwacards"),
    ("focus", "Fuwa Focus", "app.fuwafocus"),
    ("note", "Fuwa Note", "app.fuwanote"),
];

#[derive(Serialize, Deserialize, Clone)]
struct AppFile {
    enabled: bool,
    tools: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct FileSettings {
    enabled: bool,
    token: String,
    apps: BTreeMap<String, AppFile>,
}

#[derive(Deserialize)]
pub struct AppPatch {
    pub enabled: bool,
    pub tools: Vec<String>,
}

/// A change from the Experimental settings. Unknown apps and unknown tool names are dropped.
/// There is no field for the bind address or for writes.
#[derive(Deserialize)]
pub struct Patch {
    pub enabled: Option<bool>,
    pub apps: Option<BTreeMap<String, AppPatch>>,
}

#[derive(Serialize, Clone)]
pub struct ToolInfo {
    pub app: String,
    pub name: String,
    pub label: String,
}

#[derive(Serialize, Clone)]
pub struct AppStatus {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub tools: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct Status {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub token: String,
    pub apps: Vec<AppStatus>,
    pub catalog: Vec<ToolInfo>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct LogEntry {
    pub at: u64,
    pub tool: String,
    pub ok: bool,
    pub note: String,
}

static LISTENING: AtomicBool = AtomicBool::new(false);
static BOUND: AtomicU16 = AtomicU16::new(0);

#[cfg(test)]
static ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
#[cfg(test)]
static TODAY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Listen on 127.0.0.1 while the setting is on. Does nothing on a phone. Safe to call more than once.
pub fn start() {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return;
    }
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(server_thread);
    });
}

pub fn status() -> Status {
    let s = load();
    Status {
        enabled: s.enabled,
        running: LISTENING.load(Ordering::Relaxed),
        port: {
            let b = BOUND.load(Ordering::Relaxed);
            if b == 0 { 47380 } else { b }
        },
        token: s.token.clone(),
        apps: app_status(&s),
        catalog: catalog(),
    }
}

pub fn apply(patch: Patch) -> Result<Status, String> {
    let mut s = load();
    if let Some(on) = patch.enabled {
        s.enabled = on;
        if on && s.token.is_empty() {
            s.token = new_token()?;
        }
    }
    if let Some(apps) = patch.apps {
        for (id, p) in apps {
            if !APP_ORDER.iter().any(|(x, _, _)| *x == id) {
                continue;
            }
            let tools = p
                .tools
                .into_iter()
                .filter(|t| TOOLS.iter().any(|tool| tool.app == id && tool.name == t))
                .collect();
            s.apps.insert(
                id,
                AppFile {
                    enabled: p.enabled,
                    tools,
                },
            );
        }
    }
    if s.enabled && s.token.is_empty() {
        s.token = new_token()?;
    }
    save(&s)?;
    Ok(status())
}

pub fn disable() -> Status {
    let mut s = load();
    s.enabled = false;
    let _ = save(&s);
    LISTENING.store(false, Ordering::Relaxed);
    status()
}

pub fn log() -> Vec<LogEntry> {
    read_log()
}

/// Speak MCP on stdin/stdout. Used by the `fuwa-mcp` program an AI app launches.
pub fn serve_stdio() -> i32 {
    let stdin = std::io::stdin();
    let mut locked = stdin.lock();
    let mut out = std::io::stdout();
    for line in std::io::BufRead::lines(&mut locked) {
        let Ok(line) = line else { break };
        if line.len() > MAX_BODY {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(resp) = rpc(&v) {
            let _ = writeln!(out, "{resp}");
            let _ = out.flush();
        }
    }
    0
}

fn server_thread() {
    loop {
        let s = load();
        if !s.enabled || s.token.is_empty() {
            LISTENING.store(false, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(400));
            continue;
        }
        let Some(listener) = bind_preferred() else {
            LISTENING.store(false, Ordering::Relaxed);
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        if port == 0
            || !listener
                .local_addr()
                .map(|a| a.ip().is_loopback())
                .unwrap_or(false)
        {
            LISTENING.store(false, Ordering::Relaxed);
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        BOUND.store(port, Ordering::Relaxed);
        LISTENING.store(true, Ordering::Relaxed);
        let _ = listener.set_nonblocking(true);
        loop {
            let s = load();
            if !s.enabled || s.token.is_empty() {
                break;
            }
            match listener.accept() {
                Ok((sock, addr)) => {
                    if !addr.ip().is_loopback() {
                        continue;
                    }
                    let _ = sock.set_nonblocking(false);
                    let _ = sock.set_read_timeout(Some(Duration::from_secs(8)));
                    let _ = sock.set_write_timeout(Some(Duration::from_secs(8)));
                    handle_conn(sock, port);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(150))
                }
                Err(_) => break,
            }
        }
        LISTENING.store(false, Ordering::Relaxed);
    }
}

fn bind_preferred() -> Option<TcpListener> {
    for port in PORTS {
        if let Ok(l) = bind_loopback(port) {
            return Some(l);
        }
    }
    None
}

fn bind_loopback(port: u16) -> std::io::Result<TcpListener> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
    let got = listener.local_addr()?;
    if got.ip() != Ipv4Addr::LOCALHOST {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "not loopback",
        ));
    }
    Ok(listener)
}

fn handle_conn(mut sock: TcpStream, port: u16) {
    let mut buf = vec![0u8; MAX_HEADER];
    let mut n = 0;
    let header_end;
    loop {
        if n == buf.len() {
            let _ = write_raw(&mut sock, 431, "text/plain", b"headers too large");
            return;
        }
        match sock.read(&mut buf[n..]) {
            Ok(0) => return,
            Ok(k) => n += k,
            Err(_) => return,
        }
        if let Some(i) = find_header_end(&buf[..n]) {
            header_end = i;
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let rest = buf[header_end + 4..n].to_vec();
    let Some(req) = parse_head(&head) else {
        let _ = write_raw(&mut sock, 400, "text/plain", b"");
        return;
    };
    let need = req.content_length;
    if need > MAX_BODY {
        let _ = write_raw(&mut sock, 413, "text/plain", b"");
        return;
    }
    let mut body = rest;
    while body.len() < need {
        let mut tmp = [0u8; 4096];
        match sock.read(&mut tmp) {
            Ok(0) => break,
            Ok(k) => body.extend_from_slice(&tmp[..k]),
            Err(_) => return,
        }
    }
    body.truncate(need);
    let body = String::from_utf8_lossy(&body).into_owned();
    let (status, text) = respond(&req.method, &req.path, &req.headers, &body, port);
    let kind = if text.starts_with("event:") {
        "text/event-stream"
    } else {
        "application/json"
    };
    let _ = write_raw(&mut sock, status, kind, text.as_bytes());
}

struct Head {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    content_length: usize,
}

fn parse_head(head: &str) -> Option<Head> {
    let mut lines = head.split("\r\n");
    let req = lines.next()?;
    let mut bits = req.split(' ');
    let method = bits.next()?.to_string();
    let path = bits.next()?.to_string();
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim().to_string();
        if k == "content-length" {
            content_length = v.parse().unwrap_or(usize::MAX);
        }
        headers.push((k, v));
    }
    Some(Head {
        method,
        path,
        headers,
        content_length,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn respond(
    method: &str,
    path: &str,
    headers: &[(String, String)],
    body: &str,
    port: u16,
) -> (u16, String) {
    if path != "/mcp" {
        return (404, String::new());
    }
    let host = header(headers, "host").unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return (421, String::new());
    }
    if method == "GET" || method == "DELETE" {
        return (405, String::new());
    }
    if method != "POST" {
        return (405, String::new());
    }
    let s = load();
    if !s.enabled || s.token.is_empty() {
        return (403, String::new());
    }
    let Some(got) = header(headers, "authorization").and_then(|v| v.strip_prefix("Bearer ")) else {
        return (401, String::new());
    };
    if !token_eq(got.trim(), &s.token) {
        return (401, String::new());
    }
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return (
            400,
            error_body(Value::Null, -32700, "The request wasn't JSON."),
        );
    };
    if v.is_array() {
        return (
            400,
            error_body(Value::Null, -32600, "One request at a time."),
        );
    }
    match rpc(&v) {
        Some(resp) => {
            let accept = header(headers, "accept").unwrap_or("");
            if accept.contains("text/event-stream") && !accept.contains("application/json") {
                (200, format!("event: message\ndata: {resp}\n\n"))
            } else {
                (200, resp.to_string())
            }
        }
        None => (202, String::new()),
    }
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn token_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        d |= x ^ y;
    }
    d == 0
}

fn rpc(body: &Value) -> Option<Value> {
    let id = body.get("id").cloned().filter(|v| !v.is_null());
    let method = body.get("method").and_then(|m| m.as_str()).unwrap_or("");
    if id.is_none() {
        return None;
    }
    let id = id.unwrap();
    let result = match method {
        "initialize" => initialize(body.get("params")),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tool_defs() }),
        "tools/call" => return Some(tools_call(&id, body.get("params"))),
        _ => {
            return Some(
                json!({"jsonrpc":"2.0","id": id, "error": {"code": -32601, "message": "Unknown method"}}),
            );
        }
    };
    Some(json!({"jsonrpc":"2.0","id": id, "result": result}))
}

fn initialize(params: Option<&Value>) -> Value {
    let asked = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let version = if matches!(asked, "2024-11-05" | "2025-03-26" | "2025-06-18") {
        asked
    } else {
        "2025-03-26"
    };
    let on = load().enabled;
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "fuwa", "version": env!("CARGO_PKG_VERSION") },
        "instructions": if on {
            "Read-only access to the Fuwa apps this person turned on. Data stays on this computer and goes only to the AI app that connected. There are no write tools."
        } else {
            "Fuwa's local MCP server is off. Turn it on under Experimental in the app. Nothing is shared until then."
        }
    })
}

fn tool_defs() -> Vec<Value> {
    let s = load();
    if !s.enabled {
        return Vec::new();
    }
    TOOLS.iter().filter(|t| tool_on(&s, t.app, t.name)).map(|t| {
        let schema = if t.name == "note_search" {
            json!({"type":"object","properties":{"query":{"type":"string","description":"Words to look for"}},"required":["query"],"additionalProperties":false})
        } else {
            json!({"type":"object","properties":{},"additionalProperties":false})
        };
        json!({"name": t.name, "description": t.about, "inputSchema": schema})
    }).collect()
}

fn tools_call(id: &Value, params: Option<&Value>) -> Value {
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("");
    let args = params
        .and_then(|p| p.get("arguments"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let s = load();
    let result = if !s.enabled {
        Err("MCP is off.".to_string())
    } else if !TOOLS.iter().any(|t| t.name == name) {
        Err("That isn't a Fuwa tool. Writes aren't available.".to_string())
    } else if !TOOLS
        .iter()
        .any(|t| t.name == name && tool_on(&s, t.app, t.name))
    {
        Err("That tool is off in Fuwa's settings.".to_string())
    } else {
        run_tool(name, &args)
    };
    let (ok, text) = match result {
        Ok(v) => (true, v.to_string()),
        Err(e) => (false, e),
    };
    let note = if name == "note_search" {
        let q = args.get("query").and_then(|q| q.as_str()).unwrap_or("");
        format!("query {} chars", q.chars().count().min(80))
    } else {
        String::new()
    };
    remember(name, ok, &note);
    let payload = json!({
        "content": [{ "type": "text", "text": text }],
        "isError": !ok
    });
    json!({"jsonrpc":"2.0","id": id, "result": payload})
}

fn tool_on(s: &FileSettings, app: &str, name: &str) -> bool {
    s.apps
        .get(app)
        .is_some_and(|a| a.enabled && a.tools.iter().any(|t| t == name))
}

fn run_tool(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "plan_today" => plan_items(false),
        "plan_week" => plan_items(true),
        "due_dates" => plan_due(),
        "cards_due" => cards_due(),
        "deck_list" => deck_list(),
        "focus_stats" => focus_stats(),
        "habits" => habits(),
        "note_today" => note_today(),
        "note_search" => note_search(args.get("query").and_then(|q| q.as_str()).unwrap_or("")),
        _ => Err("That isn't a Fuwa tool. Writes aren't available.".into()),
    }
}

fn plan_items(week: bool) -> Result<Value, String> {
    let v = read_app("plan")?;
    let day = today_ymd();
    let start = v
        .pointer("/settings/weekStart")
        .and_then(|n| n.as_u64())
        .unwrap_or(0);
    let days = if week {
        week_days(&day, start as u32).unwrap_or_default()
    } else {
        vec![day.clone()]
    };
    let cats = names_by_id(v.get("cats"));
    let mut out = Vec::new();
    for item in v
        .get("items")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        if !item_in(item, &days, week) {
            continue;
        }
        out.push(plan_row(item, &cats));
        if out.len() == 80 {
            break;
        }
    }
    Ok(json!({ "day": day, "items": out }))
}

fn plan_due() -> Result<Value, String> {
    let v = read_app("plan")?;
    let day = today_ymd();
    let horizon = add_days(&day, 30).unwrap_or(day.clone());
    let cats = names_by_id(v.get("cats"));
    let mut rows = Vec::new();
    for item in v
        .get("items")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        if item.get("kind").and_then(|k| k.as_str()) != Some("due") || done(item) {
            continue;
        }
        let d = text(item, "day", 10);
        if d.is_empty() || d.as_str() > horizon.as_str() {
            continue;
        }
        let mut row = plan_row(item, &cats);
        row["overdue"] = json!(d.as_str() < day.as_str());
        rows.push(row);
    }
    rows.sort_by(|a, b| {
        a["day"]
            .as_str()
            .unwrap_or("")
            .cmp(b["day"].as_str().unwrap_or(""))
    });
    rows.truncate(40);
    Ok(json!({ "today": day, "due": rows }))
}

fn plan_row(item: &Value, cats: &BTreeMap<String, String>) -> Value {
    let cat = text(item, "cat", 40);
    json!({
        "title": text(item, "title", 120),
        "kind": text(item, "kind", 12),
        "day": text(item, "day", 10),
        "endDay": text(item, "endDay", 10),
        "start": text(item, "start", 5),
        "end": text(item, "end", 5),
        "at": text(item, "at", 5),
        "done": done(item),
        "category": cats.get(&cat).cloned().unwrap_or_default(),
        "note": text(item, "note", 400),
    })
}

fn item_in(item: &Value, days: &[String], week: bool) -> bool {
    let day = text(item, "day", 10);
    if day.is_empty() {
        return false;
    }
    let kind = text(item, "kind", 12);
    if kind == "span" {
        let end = {
            let e = text(item, "endDay", 10);
            if e.is_empty() { day.clone() } else { e }
        };
        let first = days.first().map(String::as_str).unwrap_or("");
        let last = days.last().map(String::as_str).unwrap_or("");
        return day.as_str() <= last && end.as_str() >= first;
    }
    if week {
        days.iter().any(|d| d == &day)
    } else {
        days.first().is_some_and(|d| d == &day)
    }
}

fn cards_due() -> Result<Value, String> {
    let v = read_app("cards")?;
    let decks = names_by_id(v.get("decks"));
    let mut latest: BTreeMap<(String, String), (u64, String)> = BTreeMap::new();
    for r in v
        .get("reviews")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        let card = text(r, "card", 80);
        let side = text(r, "side", 2);
        let at = r.get("at").and_then(|n| n.as_u64()).unwrap_or(0);
        let rating = text(r, "rating", 8);
        let key = (card, side);
        if latest.get(&key).map(|(t, _)| at >= *t).unwrap_or(true) {
            latest.insert(key, (at, rating));
        }
    }
    let mut fresh = Vec::new();
    let mut again = Vec::new();
    for card in v
        .get("cards")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        let id = text(card, "id", 80);
        let deck = decks
            .get(&text(card, "deck", 80))
            .cloned()
            .unwrap_or_default();
        let row = json!({
            "deck": deck,
            "front": text(card, "front", 160),
            "back": text(card, "back", 160),
        });
        let last = latest
            .get(&(id, "f".into()))
            .map(|(_, rating)| rating.as_str());
        match last {
            None if fresh.len() < 10 => fresh.push(row),
            Some("again") if again.len() < 30 => again.push(row),
            _ => {}
        }
    }
    Ok(json!({ "new": fresh, "again": again }))
}

fn deck_list() -> Result<Value, String> {
    let v = read_app("cards")?;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for card in v
        .get("cards")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        *counts.entry(text(card, "deck", 80)).or_default() += 1;
    }
    let mut decks = Vec::new();
    for d in v
        .get("decks")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        decks.push(json!({
            "name": text(d, "name", 80),
            "cards": counts.get(&text(d, "id", 80)).copied().unwrap_or(0),
        }));
        if decks.len() == 80 {
            break;
        }
    }
    Ok(json!({ "decks": decks }))
}

fn focus_stats() -> Result<Value, String> {
    let v = read_app("focus")?;
    let day = today_ymd();
    let mut minutes = 0u64;
    let mut sessions = 0u64;
    let mut week_m = 0u64;
    let mut week_n = 0u64;
    let days = (0..7)
        .filter_map(|i| add_days(&day, -i))
        .collect::<Vec<_>>();
    if let Some(log) = v.get("log").and_then(|l| l.as_object()) {
        for (i, d) in days.iter().enumerate() {
            let Some(row) = log.get(d) else { continue };
            let m = row.get("min").and_then(|n| n.as_u64()).unwrap_or(0);
            let n = row.get("n").and_then(|n| n.as_u64()).unwrap_or(0);
            week_m += m;
            week_n += n;
            if i == 0 {
                minutes = m;
                sessions = n;
            }
        }
    }
    Ok(json!({
        "today": day,
        "minutes_today": minutes,
        "sessions_today": sessions,
        "minutes_last_7_days": week_m,
        "sessions_last_7_days": week_n,
    }))
}

fn habits() -> Result<Value, String> {
    let v = read_app("focus")?;
    let day = today_ymd();
    let days = (0..7)
        .filter_map(|i| add_days(&day, -i))
        .collect::<Vec<_>>();
    let mut out = Vec::new();
    for h in v
        .get("habits")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        if h.get("arch").and_then(|n| n.as_u64()).unwrap_or(0) > 0 {
            continue;
        }
        let done_days = h.get("days").and_then(|d| d.as_object());
        let mins = h.get("min").and_then(|d| d.as_object());
        let done = days
            .iter()
            .filter(|d| done_days.and_then(|m| m.get(*d)).is_some())
            .count();
        out.push(json!({
            "name": text(h, "name", 80),
            "goal_per_week": h.get("goal").and_then(|n| n.as_u64()).unwrap_or(0),
            "minute_target": h.get("mins").and_then(|n| n.as_u64()).unwrap_or(0),
            "done_last_7_days": done,
            "minutes_today": mins.and_then(|m| m.get(&day)).and_then(|n| n.as_u64()).unwrap_or(0),
        }));
        if out.len() == 40 {
            break;
        }
    }
    Ok(json!({ "habits": out }))
}

fn note_today() -> Result<Value, String> {
    let v = read_app("note")?;
    let day = today_ymd();
    Ok(json!({ "day": day, "lines": note_lines(&v, Some(&day), None) }))
}

fn note_search(query: &str) -> Result<Value, String> {
    let q: String = query.trim().chars().take(80).collect();
    if q.is_empty() {
        return Err("Say what to look for.".into());
    }
    let v = read_app("note")?;
    let lines = note_lines(&v, None, Some(&q));
    Ok(json!({ "query": q, "matches": lines }))
}

fn note_lines(v: &Value, day: Option<&str>, query: Option<&str>) -> Vec<Value> {
    let mut rows: Vec<&Value> = v
        .get("lines")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
        .filter(|l| l.get("gone") != Some(&Value::Bool(true)))
        .collect();
    rows.sort_by(|a, b| {
        let da = text(a, "day", 10);
        let db = text(b, "day", 10);
        da.cmp(&db).then(
            a.get("o")
                .and_then(|n| n.as_i64())
                .unwrap_or(0)
                .cmp(&b.get("o").and_then(|n| n.as_i64()).unwrap_or(0)),
        )
    });
    let mut out = Vec::new();
    let q = query.unwrap_or("").to_lowercase();
    for line in rows {
        let d = text(line, "day", 10);
        if day.is_some_and(|want| d != want) {
            continue;
        }
        let words = text(line, "x", 240);
        if !q.is_empty() && !words.to_lowercase().contains(&q) {
            continue;
        }
        out.push(json!({ "day": d, "text": words }));
        if out.len() == if query.is_some() { 20 } else { 200 } {
            break;
        }
    }
    out
}

fn read_app(app: &str) -> Result<Value, String> {
    let id = APP_ORDER
        .iter()
        .find(|(a, _, _)| *a == app)
        .map(|(_, _, dir)| *dir)
        .ok_or("Unknown app.")?;
    let dir = app_dir(id).ok_or("The saved data couldn't be read.")?;
    match crate::state::read(&dir) {
        Ok(Some(text)) => {
            serde_json::from_str(&text).map_err(|_| "The saved data couldn't be read.".to_string())
        }
        Ok(None) => Err("There's nothing saved yet.".into()),
        Err(_) => Err("The saved data couldn't be read.".into()),
    }
}

fn app_dir(identifier: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(root) = ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(root.join(identifier));
    }
    crate::data_home().map(|d| d.join(identifier))
}

fn names_by_id(list: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for row in list.and_then(|v| v.as_array()).into_iter().flatten() {
        let id = text(row, "id", 80);
        if !id.is_empty() {
            out.insert(id, text(row, "name", 80));
        }
    }
    out
}

fn text(v: &Value, key: &str, max: usize) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .chars()
        .take(max)
        .collect()
}

fn done(v: &Value) -> bool {
    v.get("done").and_then(|n| n.as_u64()).unwrap_or(0) > 0
}

fn today_ymd() -> String {
    #[cfg(test)]
    if let Some(d) = TODAY.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return d;
    }
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn add_days(day: &str, n: i64) -> Option<String> {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    Some(
        (d + chrono::Duration::days(n))
            .format("%Y-%m-%d")
            .to_string(),
    )
}

fn week_days(day: &str, week_start: u32) -> Option<Vec<String>> {
    use chrono::Datelike;
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let wd = d.weekday().num_days_from_sunday();
    let back = (wd + 7 - week_start.min(1)) % 7;
    let start = d - chrono::Duration::days(back as i64);
    Some(
        (0..7)
            .map(|i| {
                (start + chrono::Duration::days(i))
                    .format("%Y-%m-%d")
                    .to_string()
            })
            .collect(),
    )
}

fn catalog() -> Vec<ToolInfo> {
    TOOLS
        .iter()
        .map(|t| ToolInfo {
            app: t.app.into(),
            name: t.name.into(),
            label: t.label.into(),
        })
        .collect()
}

fn app_status(s: &FileSettings) -> Vec<AppStatus> {
    APP_ORDER
        .iter()
        .map(|(id, name, _)| {
            let a = s.apps.get(*id);
            AppStatus {
                id: (*id).into(),
                name: (*name).into(),
                enabled: a.map(|a| a.enabled).unwrap_or(false),
                tools: a.map(|a| a.tools.clone()).unwrap_or_default(),
            }
        })
        .collect()
}

fn blank() -> FileSettings {
    FileSettings {
        enabled: false,
        token: String::new(),
        apps: BTreeMap::new(),
    }
}

fn load() -> FileSettings {
    let Some(path) = settings_path() else {
        return blank();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return blank();
    };
    serde_json::from_str(&text).unwrap_or_else(|_| blank())
}

fn save(s: &FileSettings) -> Result<(), String> {
    let Some(path) = settings_path() else {
        return Err("Couldn't save the MCP setting.".into());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

fn cfg_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(root) = ROOT.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(root.join("fuwa"));
    }
    crate::shared_dir()
}

fn settings_path() -> Option<PathBuf> {
    Some(cfg_dir()?.join("mcp.json"))
}

fn new_token() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|_| "Couldn't make a token.".to_string())?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn remember(tool: &str, ok: bool, note: &str) {
    if tool.is_empty() {
        return;
    }
    let mut rows = read_log();
    rows.push(LogEntry {
        at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        tool: tool.chars().take(40).collect(),
        ok,
        note: note.chars().take(80).collect(),
    });
    if rows.len() > LOG_KEEP {
        let drop_n = rows.len() - LOG_KEEP;
        rows.drain(0..drop_n);
    }
    let Some(path) = cfg_dir().map(|d| d.join("mcp-log.json")) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string(&rows) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn read_log() -> Vec<LogEntry> {
    let Some(path) = cfg_dir().map(|d| d.join("mcp-log.json")) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn error_body(id: Value, code: i32, message: &str) -> String {
    json!({"jsonrpc":"2.0","id": id, "error": {"code": code, "message": message}}).to_string()
}

fn write_raw(sock: &mut TcpStream, status: u16, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        421 => "Misdirected Request",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes())?;
    sock.write_all(body)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn hold() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn isolated() -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("fuwa-mcp-{}-{}", std::process::id(), unique()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("fuwa")).unwrap();
        *ROOT.lock().unwrap() = Some(root.clone());
        *TODAY.lock().unwrap() = Some("2026-12-06".into());
        root
    }

    fn unique() -> u64 {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        N.fetch_add(1, Ordering::Relaxed)
    }

    fn call(token: &str, tool: &str, args: Value) -> (u16, Value) {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": tool, "arguments": args }
        });
        let headers = vec![
            ("host".into(), "127.0.0.1:47380".into()),
            ("authorization".into(), format!("Bearer {token}")),
            ("accept".into(), "application/json".into()),
        ];
        let (status, text) = respond("POST", "/mcp", &headers, &body.to_string(), 47380);
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    #[test]
    fn it_binds_127_0_0_1_and_nothing_else() {
        let _hold = hold();
        let listener = bind_loopback(0).unwrap();
        let addr = listener.local_addr().unwrap();
        assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
        assert!(addr.ip().is_loopback());
    }

    #[test]
    fn off_by_default_and_a_stranger_host_or_a_bad_token_sees_nothing() {
        let _hold = hold();
        let root = isolated();
        let st = status();
        assert!(!st.enabled);
        assert!(st.token.is_empty());
        assert_eq!(st.port, 47380);
        let (status_code, body) = respond(
            "POST",
            "/mcp",
            &[("host".into(), "127.0.0.1:47380".into())],
            "{}",
            47380,
        );
        assert_eq!(status_code, 403);
        assert!(!body.contains("milk"));

        let on = apply(Patch {
            enabled: Some(true),
            apps: Some(BTreeMap::from([(
                "note".into(),
                AppPatch {
                    enabled: true,
                    tools: vec!["note_today".into(), "add_card".into()],
                },
            )])),
        })
        .unwrap();
        assert!(on.enabled);
        assert_eq!(on.token.len(), 64);
        assert_eq!(
            on.apps.iter().find(|a| a.id == "note").unwrap().tools,
            vec!["note_today".to_string()]
        );
        std::fs::create_dir_all(root.join("app.fuwanote")).unwrap();
        crate::state::write(
            &root.join("app.fuwanote"),
            r#"{"v":1,"lines":[{"id":"a","day":"2026-12-06","o":1,"x":"buy milk","m":[],"ed":1},{"id":"b","day":"2026-12-05","o":1,"x":"secret milk","m":[],"ed":1,"gone":true}]}"#,
        )
        .unwrap();

        let (code, _) = respond(
            "POST",
            "/mcp",
            &[("host".into(), "evil.example:47380".into()), ("authorization".into(), format!("Bearer {}", on.token))],
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"note_today","arguments":{}}}).to_string(),
            47380,
        );
        assert_eq!(code, 421);
        let (code, body) = respond(
            "POST",
            "/mcp",
            &[
                ("host".into(), "0.0.0.0:47380".into()),
                ("authorization".into(), format!("Bearer {}", on.token)),
            ],
            "{}",
            47380,
        );
        assert_eq!(code, 421);
        assert!(!body.contains("milk"));
        let (code, body) = call(
            "not-the-token-not-the-token-not-the-token-not-the-token!!",
            "note_today",
            json!({}),
        );
        assert_eq!(code, 401);
        assert!(!body.to_string().contains("milk"));

        let (code, body) = call(&on.token, "note_today", json!({}));
        assert_eq!(code, 200);
        assert!(body.to_string().contains("buy milk"));
        assert!(!body.to_string().contains("secret milk"));
        let (code, body) = call(&on.token, "note_search", json!({"query": "milk"}));
        assert_eq!(code, 200, "{body}");
        assert!(
            body["result"]["isError"].as_bool().unwrap_or(true),
            "search is off until that tool is on"
        );
        let (code, body) = call(&on.token, "add_card", json!({}));
        assert_eq!(code, 200);
        assert!(body.to_string().contains("Writes aren't available"));

        let rows = log();
        assert!(rows.iter().any(|r| r.tool == "note_today" && r.ok));
        disable();
        let (code, _) = call(&on.token, "note_today", json!({}));
        assert_eq!(code, 403);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn plan_focus_and_cards_read_only_what_was_turned_on() {
        let _hold = hold();
        let root = isolated();
        std::fs::create_dir_all(root.join("com.novuchuu.fuwaplan")).unwrap();
        crate::state::write(
            &root.join("com.novuchuu.fuwaplan"),
            r#"{"cats":[{"id":"c","name":"School"}],"items":[{"id":"1","kind":"due","title":"Lab","cat":"c","day":"2026-12-06","at":"23:59","note":"page 4"},{"id":"2","kind":"event","title":"Shift","cat":"c","day":"2026-12-07","start":"09:00","end":"17:00"},{"id":"3","kind":"due","title":"Old essay","day":"2026-12-01"}],"settings":{"weekStart":0}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(root.join("app.fuwafocus")).unwrap();
        crate::state::write(
            &root.join("app.fuwafocus"),
            r#"{"log":{"2026-12-06":{"min":25,"n":1},"2026-12-05":{"min":10,"n":1}},"habits":[{"name":"Read","goal":5,"mins":20,"days":{"2026-12-06":1},"min":{"2026-12-06":25},"arch":0},{"name":"Old","goal":1,"mins":0,"days":{},"min":{},"arch":5}]}"#,
        )
        .unwrap();
        std::fs::create_dir_all(root.join("app.fuwacards")).unwrap();
        crate::state::write(
            &root.join("app.fuwacards"),
            r#"{"format":5,"decks":[{"id":"d","name":"Spanish"}],"cards":[{"id":"a","deck":"d","front":"hola","back":"hello"},{"id":"b","deck":"d","front":"adios","back":"bye"}],"reviews":[{"id":"r","card":"b","side":"f","rating":"again","at":10}],"media":[{"id":"img:1","data":"SECRETDATA"}]}"#,
        )
        .unwrap();
        let on = apply(Patch {
            enabled: Some(true),
            apps: Some(BTreeMap::from([
                (
                    "plan".into(),
                    AppPatch {
                        enabled: true,
                        tools: vec!["plan_today".into(), "due_dates".into()],
                    },
                ),
                (
                    "focus".into(),
                    AppPatch {
                        enabled: true,
                        tools: vec!["focus_stats".into(), "habits".into()],
                    },
                ),
                (
                    "cards".into(),
                    AppPatch {
                        enabled: true,
                        tools: vec!["cards_due".into(), "deck_list".into()],
                    },
                ),
            ])),
        })
        .unwrap();
        let (_, today) = call(&on.token, "plan_today", json!({}));
        let text = today.to_string();
        assert!(text.contains("Lab"), "{text}");
        assert!(!text.contains("Shift"), "{text}");
        let (_, due) = call(&on.token, "due_dates", json!({}));
        let text = due.to_string();
        assert!(text.contains("Old essay") && text.contains("Lab"), "{text}");
        let (_, stats) = call(&on.token, "focus_stats", json!({}));
        assert!(stats.to_string().contains("25"));
        let (_, habits) = call(&on.token, "habits", json!({}));
        let text = habits.to_string();
        assert!(text.contains("Read") && !text.contains("Old"), "{text}");
        let (_, cards) = call(&on.token, "cards_due", json!({}));
        let text = cards.to_string();
        assert!(text.contains("hola") && text.contains("adios"), "{text}");
        assert!(!text.contains("SECRETDATA"), "{text}");
        let (_, decks) = call(&on.token, "deck_list", json!({}));
        assert!(decks.to_string().contains("Spanish"));
        let (_, week) = call(&on.token, "plan_week", json!({}));
        assert!(week.to_string().contains("off"), "{week}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
