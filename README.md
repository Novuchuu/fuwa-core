<p align="center">
  <img src="docs/images/fuwa-hero-banner.jpg" alt="Fuwa — Focus, Plan, Note, Cards and Hub in soft sage and flower tones" width="920">
</p>

# fuwa-core

Shared library for the **Fuwa** apps — the same saving, sync, look, and pairing code, so one fix blossoms in every app at once.

Fuwa is **local-first**: your data stays on your devices. The network is only for syncing between *your* phones and PCs (Wi‑Fi, USB, hotspot), or, if you turn it on, downloading a specific release from GitHub. No accounts, no cloud backends, no telemetry.

| App | What it does |
| --- | --- |
| [Fuwa Focus](https://github.com/Novuchuu/fuwa-focus) | Focus timer and habits, with a little companion |
| [Fuwa Plan](https://github.com/Novuchuu/fuwa-plan) | Soft planner for shifts, gigs, classes and due dates |
| [Fuwa Note](https://github.com/Novuchuu/fuwa-note) | One quiet page of notes a day |
| [Fuwa Cards](https://github.com/Novuchuu/Fuwa-card) | Flashcards and review |
| [Fuwa Hub](https://github.com/Novuchuu/fuwa-hub) | Today dashboard for all four on your PC |

<p align="center">
  <img src="docs/images/fuwa-focus.png" alt="Fuwa Focus" width="160">
  <img src="docs/images/fuwa-plan.png" alt="Fuwa Plan" width="160">
  <img src="docs/images/fuwa-note.png" alt="Fuwa Note" width="160">
  <img src="docs/images/fuwa-cards.png" alt="Fuwa Cards" width="160">
  <img src="docs/images/fuwa-hub.png" alt="Fuwa Hub" width="280">
</p>

<p align="center"><sub>Screenshots from each app’s dev build (browser preview). Hub is shown at desktop width.</sub></p>

---

## What lives here

| Part | What it is |
| --- | --- |
| **`rust/`** (crate `fuwa-core`) | Native code without Tauri — see the Rust modules table below. |
| **`src/native.ts`** | The page’s side of the native calls (notifications, data file, backups, buzz, clipboard, sync). Does nothing in a plain browser. |
| **`src/saver.svelte.ts`** | Saving in batches (`save()`, `saveNow()`), to the data file in the app or `localStorage` in a browser. |
| **`src/merge.ts`** | Three-way merge for sync: lists matched by id, fields compared one by one. A row that only has `mod` still lets the newer time win. A row stamped with `touch` uses a per-device version, so a wrong clock cannot pick the winner, and `bury` leaves a tombstone so a delete does not come back. |
| **`src/sync.svelte.ts`** | Running syncs: auto sync on phones, answering other devices, pairing questions, versions, “Update from the PC”. After a sync both sides compare a fingerprint, and a large incoming change can be undone. A short history stays on this device. |
| **`src/hold.svelte.ts`**, **`src/ui/HoldMenu.svelte`** | Tap to open, press and hold (or right-click) for quick actions. |
| **`src/back.svelte.ts`** | The phone’s Back gesture closes the newest sheet or menu first. |
| **`src/ui/Sheet.svelte`** | A sheet that slides up from the bottom. |
| **`src/ui/SyncPage.svelte`**, **`PairAsk.svelte`**, **`SyncToast.svelte`** | Settings → Sync, the pairing questions, and the “Synced with …” line. |
| **`src/versions.ts`**, **`src/ui/UpdateBanner.svelte`** | Version checks between paired devices, and the small “has a newer version” card under the top bar. On a PC that card can update from a paired phone, or, if you ask, from GitHub Releases. |
| **`src/mcp.ts`**, **`src/ui/McpSettings.svelte`**, **`rust/src/mcp.rs`** | Experimental local MCP server. Off unless turned on. `127.0.0.1` only. Read-only. |
| **`src/dates.ts`** | Plain local days (`"2026-11-27"`), clock times, weeks. |
| **`src/look/tokens.css`** | The Fuwa look as CSS variables: four built-in themes (**White Bouquet**, **Carnation Shadow**, **Night Bouquet**, **Everscape Dusk**) and two font stacks. Taken from Fuwa Focus 0.5.0. |
| **`src/look/base.css`** | Body text, headings, focus ring and reduced motion — the same in every app. |
| **`src/look/themes.ts`** | Themes from four colours (`tokens()`), readability checks, “Make it readable”, dark partners, colours from a picture. |
| **`src/look/skins.ts`** | The list of built-in themes (names, swatches, light or dark). |
| **`android/`** | `padForSystemBars()` pads the Android page by the status bar, cutout, gesture bar and keyboard; bars match that app’s page colour. `BackgroundSync` is an inexact Wi‑Fi alarm, off until the app turns it on, with no notification. `setEnabled`, `due` and `clearDue` are `@JvmStatic`, so Rust can call them. |

### Rust crate (`fuwa-core`)

| Module | Role |
| --- | --- |
| `state` | The data file, never half-written |
| `backup` | One file a day, 14 kept |
| `mine` | People’s own files (content-addressed media) |
| `p2p` | Pairing and Wi‑Fi sync (Noise + SPAKE2, no server). Paired devices introduce each other; forgetting one spreads. Public addresses refused |
| `share` | One pairing for every app on this computer, lost-device revoke, opt-in background-sync switch |
| `near` | Reach a paired device on hotspot or USB cable |
| `away` | Optional encrypted folder sync, off by default; remembered address tried first; pictures and sounds content-addressed and resumable |
| `syncd` | Windows/Linux one-shot background helper: one quiet pass with paired devices on this network, or the encrypted folder when that is on, then exit |
| `release` / `update` | minisign + SHA256 verification; PC update paths from paired devices |
| `mcp` | Local read-only MCP (`127.0.0.1`) |
| `hub` | Local inbox commands for Fuwa Hub (see below) |

Each app calls `fuwa_core::configure(AppInfo { … })` once with its name, version, data format and its own ports.

---

## Using it in an app

The app’s folder sits next to this one (`Documents\fuwa-plan` and `Documents\fuwa-core`).

- **Page**: `svelte.config.js` has `kit.alias: { '@fuwa/core': '../../fuwa-core/src' }`, and `vite.config.js` has `resolve.dedupe` for `svelte` and the `@tauri-apps/*` packages (this folder needs no `npm install` of its own for the app to build). Import as `@fuwa/core/native`, `@fuwa/core/ui/Sheet.svelte`, …
- **Native**: `src-tauri/Cargo.toml` has `fuwa-core = { path = "../../../fuwa-core/rust" }`; the app’s `lib.rs` keeps thin `#[tauri::command]`s that call it (see Fuwa Plan’s `lib.rs` and `sync.rs`).
- **Android**: `gen/android/app/build.gradle.kts` adds `java.srcDir(file("../../../../../../fuwa-core/android/src/main/java"))` (the sibling folder, same place as the crate). `MainActivity` keeps `enableEdgeToEdge()`, then calls `padForSystemBars()` after `super.onCreate`. Leave the window background as that app’s page colour. For Wi‑Fi pairing, declare `android.permission.ACCESS_LOCAL_NETWORK`, keep a `LocalNetworkPermission(this)` field in `MainActivity`, and call its `attach(webView)` in `onWebViewCreate`. Android 17 and later can then ask for access when the user pairs or taps **Sync now**.
- **Look**: the app’s `app.css` starts with its font imports, then `@import "@fuwa/core/look/tokens.css";` and `@import "@fuwa/core/look/base.css";`, then its own layout. The fonts stay in the app (`@fontsource/shippori-mincho` 400/500 and `@fontsource/zen-maru-gothic` 400/500/700 in its `package.json`), because this folder has no `node_modules` of its own when an app builds. Pick a theme with `data-skin` on `<html>`; a theme someone made gets `data-skin="custom"` and the variables from `tokens()` set on `<html>`.
- Core’s screens use `--bg`, `--card-solid` (falling back to `--card`), `--ink`, `--soft`, `--rule`, `--rule-strong`, `--accent-soft` and `--danger`. `tokens.css` and `tokens()` set all of them; `--soft` is the older name for `--ink-soft` and follows it.

---

## Ports and ids

Each app passes its ports in `AppInfo` from that app’s `lib.rs`, so two Fuwa apps on one device listen on different ports. Note’s dev server is http://localhost:1460 so Plan can keep http://localhost:1430. Dev and Hub do not sync. When `TAURI_DEV_HOST` is set, Note’s HMR port is 1461.

| App | Identifier | Dev URL | Sync TCP | Discovery |
| --- | --- | --- | --- | --- |
| Focus | `app.fuwafocus` | http://localhost:1420 | 47321 | 47322 |
| Plan | `com.novuchuu.fuwaplan` | http://localhost:1430 | 47323 | 47324 |
| Dev | `app.fuwadev` | http://localhost:1440 | none | none |
| Hub | `com.novuchuu.fuwahub` | http://localhost:1450 | none | none |
| Note | `app.fuwanote` | http://localhost:1460 | 47331 | 47332 |
| Cards | `app.fuwacards` | http://localhost:1470 | 47325 | 47326 |

`SYNC_FORMAT` stays in that same `lib.rs`. Core does not define it. Pick the next free pair for a new app and add it to this table.

For Linux and Android, open the same app on both devices. On Linux, choose **Settings → Sync → Show a code**. If the phone cannot discover it, enter the six digits and the displayed local address under **Direct address**. QR and direct pairing need the app’s TCP port. Automatic discovery also needs its UDP port on the trusted LAN.

<p align="center">
  <img src="docs/images/fuwa-sync-promo.jpg" alt="Your devices sync quietly over your own network — no cloud in the middle" width="720">
</p>

---

## Optional Tailscale sync

Pair normally on Wi‑Fi first. Connect both devices to Tailscale, then enter each other’s Tailscale IPv4 under **Settings → Sync → Tailscale sync** in the same Fuwa app on both devices. This opts in only that paired device, in that app. Keep the receiver awake and listening. **Sync now** tries the local network first, then the saved address. Pairing, discovery, updates, and automatic sync stay local. **Turn off** removes this app’s address; forgetting the pair removes its consent too. The app still checks the saved pairing identity. Allow only the required TCP sync port between your devices in your tailnet policy and host firewall; don’t forward it on a router. An address can be in the Tailscale range without being on Tailscale, so the address check does not replace those network rules or the app’s pairing authentication.

App shells expose `sync_tailnet_address(id)` and `sync_set_tailnet_address(id, address)`. The latter accepts null to remove the setting. Their existing `sync_open` can opt into the fallback only when the call includes `allowTailnet: true`; all other callers keep the LAN-only path.

---

## Background sync on Windows

`fuwa_core::syncd::run` does one quiet pass and exits. No window, no notification, no server. It talks only to devices this computer has already paired, and only on this network (a public address is refused before any connection). If none of them can be reached and the encrypted folder is on, it merges that folder instead. While background sync is off it returns without reading the app’s files and without opening a socket. Each try is appended to `sync/history.json` in the app’s data folder. The Sync page shows those notes when the app exposes `sync_history`.

Ship it with Tauri’s `bundle.externalBin`, not an NSIS hook. Tauri 2’s NSIS bundler copies the sidecar into the install folder and strips `-<target-triple>`, so the file next to the app exe is `fuwa-syncd.exe`. `tauri build` stops if that staged file is missing, instead of producing an installer whose startup entry points at a file it did not ship. An NSIS hook runs on the machine that installs the app and cannot see the cargo target directory.

**1. `src-tauri/src/bin/fuwa-syncd.rs`**

Copy the `AppInfo` this app already passes to `configure`. The identifier is the one in the table above.

```rust
//! Quiet background sync. No window. Exits when the pass finishes.
#![cfg_attr(windows, windows_subsystem = "windows")]

const INFO: fuwa_core::AppInfo = fuwa_core::AppInfo {
    scheme: "fuwaplan",
    slug: "fuwa-plan",
    version: env!("CARGO_PKG_VERSION"),
    format: 1, // SYNC_FORMAT from this app's lib.rs
    tcp_port: 47323,
    discovery_port: 47324,
};

fn data_dir() -> Option<std::path::PathBuf> {
    fuwa_core::syncd::app_data_dir("com.novuchuu.fuwaplan")
}

fn main() {
    fuwa_core::configure(INFO);
    std::process::exit(fuwa_core::syncd::run(fuwa_core::syncd::SyncdConfig {
        app_id: INFO.slug,
        data_dir_resolver: data_dir,
        lists: &[], // or the page's list keys, for example &["items"]
    }));
}
```

Focus uses `app.fuwafocus` and ports 47321/47322, Note `app.fuwanote` and 47331/47332, Cards `app.fuwacards` and 47325/47326. `lists` left empty treats every top-level array of `{ id }` records as a list.

In `src-tauri/Cargo.toml`:

```toml
[[bin]]
name = "fuwa-syncd"
path = "src/bin/fuwa-syncd.rs"
```

**2. `src-tauri/tauri.conf.json`**

```json
"bundle": {
  "externalBin": ["binaries/fuwa-syncd"]
}
```

The path is relative to `tauri.conf.json`. The file on disk must be named with the target triple, for example `src-tauri/binaries/fuwa-syncd-x86_64-pc-windows-msvc.exe`.

**3. Build it before `tauri build`**

`package.json`:

```json
"build:syncd": "cargo build --release --bin fuwa-syncd --manifest-path src-tauri/Cargo.toml && node scripts/stage-syncd.mjs",
"desktop": "npm run build:syncd && tauri build"
```

`scripts/stage-syncd.mjs`:

```js
import { execSync } from 'node:child_process';
import { copyFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';

const host = execSync('rustc -vV', { encoding: 'utf8' }).match(/host: (\S+)/)[1];
const ext = host.includes('windows') ? '.exe' : '';
const targetDir = process.env.CARGO_TARGET_DIR || join('src-tauri', 'target');
const src = join(targetDir, 'release', `fuwa-syncd${ext}`);
const destDir = join('src-tauri', 'binaries');
mkdirSync(destDir, { recursive: true });
copyFileSync(src, join(destDir, `fuwa-syncd-${host}${ext}`));
```

**Startup entry, and the fallback.** Call this from startup and from `sync_set_background`, after the shared switch is saved. The value name is `fuwa-syncd-<slug>`, so the four apps do not replace one another. When the switch is off the value is removed. When `fuwa-syncd.exe` is missing, the entry is `"<app exe>" --fuwa-background`.

```rust
if let Ok(exe) = std::env::current_exe() {
    let _ = fuwa_core::syncd::apply_windows_startup(&root, &exe, fuwa_core::app().slug);
}
```

**Linux (systemd user timer).** On Linux desktop builds, call [`syncd::apply_linux_systemd_user`](rust/src/syncd.rs) from the same places as the Windows helper (startup and after the background toggle). It writes `~/.config/systemd/user/fuwa-syncd-<slug>.{service,timer}`, reloads systemd, and enables the timer when background sync is on (`pairing/background.json` missing counts as on; `{"on":false}` removes the units). Each tick runs one `fuwa-syncd` pass; when the switch is off, [`run`](rust/src/syncd.rs) exits without reading app data. Prefer `fuwa-syncd` beside the app binary, same as Windows.

```rust
#[cfg(target_os = "linux")]
if let Ok(exe) = std::env::current_exe() {
    let syncd = exe.parent().map(|d| d.join(fuwa_core::syncd::helper_name())).filter(|p| p.is_file()).unwrap_or(exe);
    let _ = fuwa_core::syncd::apply_linux_systemd_user(
        &root,
        &syncd,
        fuwa_core::app().slug,
        fuwa_core::syncd::LINUX_DEFAULT_INTERVAL_SECS,
    );
}
```

Log in with **lingering** enabled (`loginctl enable-linger $USER`) so user timers run after logout, when you want background sync without keeping a session open.

**NixOS / home-manager.** This flake exports `homeManagerModules.fuwa-syncd`. Import it and set `programs.fuwa.backgroundSync` with the app’s `fuwa-syncd` package:

```nix
imports = [ inputs.fuwa-core.homeManagerModules.fuwa-syncd ];

programs.fuwa.backgroundSync = {
  enable = true;
  package = inputs.fuwa-core.packages.${pkgs.system}.fuwa-syncd; # app flakes substitute their own build
  appId = "fuwa-plan";
  interval = "30min";
};
```

Handle the flag before any window exists, with the same `run` call. Otherwise the fallback only leaves a wake file and nothing syncs until the next launch.

```rust
fn main() {
    if std::env::args().any(|arg| arg == "--fuwa-background") {
        fuwa_core::configure(INFO);
        std::process::exit(fuwa_core::syncd::run(fuwa_core::syncd::SyncdConfig {
            app_id: INFO.slug,
            data_dir_resolver: data_dir,
            lists: &[],
        }));
    }
    // the normal app window
}
```

So the Sync page can show the helper’s notes, add this command and include it in `generate_handler`:

```rust
#[tauri::command]
fn sync_history(app: tauri::AppHandle) -> Vec<fuwa_core::syncd::Note> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| fuwa_core::syncd::read_history(&dir.join("sync")))
        .unwrap_or_default()
}
```

---

## Updating a PC from a phone

When a paired phone is on a newer version, the PC’s update card says so. If the phone has saved that version’s Windows installer, Update copies it over Wi‑Fi. The copy is kept only when `SHA256SUMS.txt` matches the file and a minisign signature of that sums file checks out. The installer is not opened until the person taps Update, and it is not run silently. Download release is separate: it fetches that one version from `https://github.com/Novuchuu/<repo>/releases/` and checks it the same way. Each app sets the public key with `fuwa_core::release::set_pubkey` (an Ed25519 minisign key, `minisign -G -E`). The private key is not in this repo. The commands each app adds are in the pull request for 0.5.0.

---

## Hub commands (local inbox)

Fuwa Hub adds or edits items by dropping small JSON files in `<data_home>/fuwa/inbox/<app>/` (apps: `focus`, `plan`, `note`, `cards`). Each app polls while open, applies through its page store, deletes the file, and refreshes `<data_home>/fuwa/today/<app>.json` for the Hub dashboard. No network, ports, or tokens.

Thin Tauri commands (include in `generate_handler`):

```rust
#[tauri::command]
fn hub_write_command(app: String, name: String, json: String) -> Result<(), String> {
    fuwa_core::hub::write_command(&app, &name, &json)
}
#[tauri::command]
fn hub_inbox_list(app: String) -> Result<Vec<fuwa_core::hub::InboxFile>, String> {
    fuwa_core::hub::inbox_list(&app)
}
#[tauri::command]
fn hub_inbox_delete(app: String, name: String) -> Result<(), String> {
    fuwa_core::hub::inbox_delete(&app, &name)
}
#[tauri::command]
fn hub_inbox_reject(app: String, name: String, body: String, err: String) -> Result<(), String> {
    fuwa_core::hub::inbox_reject(&app, &name, &body, &err)
}
#[tauri::command]
fn hub_read_today(app: String) -> Result<Option<String>, String> {
    fuwa_core::hub::read_today(&app)
}
#[tauri::command]
fn hub_write_today(app: String, json: String) -> Result<(), String> {
    fuwa_core::hub::write_today(&app, &json)
}
#[tauri::command]
fn hub_commands_enabled(app: tauri::AppHandle) -> bool {
    app.path().app_data_dir().ok().map(|d| fuwa_core::hub::hub_commands_enabled(&d)).unwrap_or(true)
}
#[tauri::command]
fn hub_set_commands_enabled(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fuwa_core::hub::set_hub_commands_enabled(&dir, on)
}
#[tauri::command]
fn hub_seen_ids(app: tauri::AppHandle) -> Vec<String> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| fuwa_core::hub::hub_seen_ids(&d))
        .unwrap_or_default()
}
#[tauri::command]
fn hub_seen_add(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fuwa_core::hub::hub_seen_remember(&dir, &id)
}
```

Page: `startHubInbox` from `@fuwa/core/hub` with per-entity handlers; Hub side: `writeHubCommand`.

---

## Experimental MCP

Desktop only, and off until Settings → Experimental is turned on. The server binds to `127.0.0.1`, requires the per-install token, and exposes the read-only tools the person checked. `ui/McpSettings.svelte` is the section an app drops into its settings. `fuwa_core::mcp::start()` is what makes it listen while the app is open.

---

## Checks

From this repository’s root:

```
npm install
npm test            # merge and dates
npm run check       # types
cd rust && cargo test
```

For CI parity before a PR, use `npm run verify` and `cd rust && cargo test` (see `AGENTS.md`).