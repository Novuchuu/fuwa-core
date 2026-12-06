# fuwa-core

Shared code for the Fuwa apps (Fuwa Focus, Fuwa Note, Fuwa Plan, and the next ones), so a fix lands in every
app at once. Fuwa Plan, Fuwa Focus and Fuwa Note are built on it.

| Part | What it is |
| --- | --- |
| `rust/` (crate `fuwa-core`) | Native code without Tauri: `state` (the data file, never half-written), `backup` (one file a day, 14 kept), `mine` (people's own files), `p2p` (pairing and Wi-Fi sync: Noise + SPAKE2, no server; paired devices introduce each other, and forgetting one spreads). `share` keeps one pairing for every app on this computer, a lost-device revoke, and an opt-in background-sync switch. `near` reaches a paired device on a hotspot or a USB cable, and refuses a public address. `away` is an optional encrypted file in a folder the person picks, off by default. A remembered address is tried first. Pictures and sounds are content-addressed and can resume. Each app calls `fuwa_core::configure(AppInfo { … })` once with its name, version, data format and its own ports. |
| `src/native.ts` | The page's side of the native calls (notifications, data file, backups, buzz, clipboard, sync). Does nothing in a plain browser. |
| `src/saver.svelte.ts` | Saving in batches (`save()`, `saveNow()`), to the data file in the app or localStorage in a browser. |
| `src/merge.ts` | Three-way merge for sync: lists matched by id, fields compared one by one. A row that only has `mod` still lets the newer time win, so saved data stays as it is. A row stamped with `touch` uses a per-device version, so a wrong clock cannot pick the winner, and `bury` leaves a tombstone so a delete does not come back. |
| `src/sync.svelte.ts` | Running syncs: auto sync on phones, answering other devices, pairing questions, versions, "Update from the PC". After a sync both sides compare a fingerprint, and a large incoming change can be undone. A short history stays on this device. |
| `src/hold.svelte.ts`, `src/ui/HoldMenu.svelte` | Tap to open, press and hold (or right-click) for quick actions. |
| `src/back.svelte.ts` | The phone's Back gesture closes the newest sheet or menu first. |
| `src/ui/Sheet.svelte` | A sheet that slides up from the bottom. |
| `src/ui/SyncPage.svelte`, `PairAsk.svelte`, `SyncToast.svelte` | Settings → Sync, the pairing questions, and the "Synced with …" line. |
| `src/versions.ts`, `src/ui/UpdateBanner.svelte` | Version checks between paired devices, and the small "has a newer version" card under the top bar. On a PC that card can update from a paired phone, or, if you ask, from GitHub Releases. |
| `src/mcp.ts`, `src/ui/McpSettings.svelte`, `rust/src/mcp.rs` | Experimental local MCP server. Off unless turned on. 127.0.0.1 only. Read-only. |
| `src/dates.ts` | Plain local days ("2026-11-27"), clock times, weeks. |
| `src/look/tokens.css` | The Fuwa look as CSS variables: the four built-in themes (White Bouquet, Carnation Shadow, Night Bouquet, Everscape Dusk) and the two font stacks. Taken from Fuwa Focus 0.5.0. |
| `src/look/base.css` | Body text, headings, focus ring and reduced motion, the same in every app. |
| `src/look/themes.ts` | Themes made from four colours (`tokens()`), readability checks, "Make it readable", dark partners, colours from a picture. |
| `src/look/skins.ts` | The list of built-in themes (names, swatches, light or dark). |
| `android/` | `padForSystemBars()`: pads the Android page by the status bar, the display cutout, the gesture bar and the keyboard. The bars show that app's own page colour. `BackgroundSync` is an inexact Wi-Fi alarm, off until the app turns it on, with no notification. |

## Using it in an app

The app's folder sits next to this one (`Documents\fuwa-plan` and `Documents\fuwa-core`).

- **Page**: `svelte.config.js` has `kit.alias: { '@fuwa/core': '../../fuwa-core/src' }`, and `vite.config.js` has
  `resolve.dedupe` for `svelte` and the `@tauri-apps/*` packages (this folder needs no `npm install` of its own
  for the app to build). Import as `@fuwa/core/native`, `@fuwa/core/ui/Sheet.svelte`, …
- **Native**: `src-tauri/Cargo.toml` has `fuwa-core = { path = "../../../fuwa-core/rust" }`; the app's `lib.rs`
  keeps thin `#[tauri::command]`s that call it (see Fuwa Plan's `lib.rs` and `sync.rs`).
- **Android**: `gen/android/app/build.gradle.kts` adds
  `java.srcDir(file("../../../../../../fuwa-core/android/src/main/java"))` (the sibling folder, same place as the crate).
  `MainActivity` keeps `enableEdgeToEdge()`, then calls `padForSystemBars()` after `super.onCreate`. Leave the window
  background as that app's page colour.
- **Look**: the app's `app.css` starts with its font imports, then `@import "@fuwa/core/look/tokens.css";` and
  `@import "@fuwa/core/look/base.css";`, then its own layout. The fonts stay in the app (`@fontsource/shippori-mincho`
  400/500 and `@fontsource/zen-maru-gothic` 400/500/700 in its `package.json`), because this folder has no
  `node_modules` of its own when an app builds. Pick a theme with `data-skin` on `<html>`; a theme someone made
  gets `data-skin="custom"` and the variables from `tokens()` set on `<html>`.
- Core's screens use `--bg`, `--card-solid` (falling back to `--card`), `--ink`, `--soft`, `--rule`, `--rule-strong`,
  `--accent-soft` and `--danger`. `tokens.css` and `tokens()` set all of them; `--soft` is the older name for
  `--ink-soft` and follows it.

## Ports and ids

Each app passes its ports in `AppInfo` from that app's `lib.rs`, so two Fuwa apps on one device listen on different ports. Note's dev server is http://localhost:1460 so Plan can keep http://localhost:1430. Dev and Hub do not sync. When `TAURI_DEV_HOST` is set, Note's HMR port is 1461.

| App | Identifier | Dev URL | Sync TCP | Discovery |
| --- | --- | --- | --- | --- |
| Focus | `app.fuwafocus` | http://localhost:1420 | 47321 | 47322 |
| Plan | `com.novuchuu.fuwaplan` | http://localhost:1430 | 47323 | 47324 |
| Dev | `app.fuwadev` | http://localhost:1440 | none | none |
| Hub | `app.fuwahub` | http://localhost:1450 | none | none |
| Note | `app.fuwanote` | http://localhost:1460 | 47331 | 47332 |
| Cards | `app.fuwacards` | http://localhost:1470 | 47325 | 47326 |

`SYNC_FORMAT` stays in that same `lib.rs`. Core does not define it. Pick the next free pair for a new app and add it to this table.

## Updating a PC from a phone

When a paired phone is on a newer version, the PC's update card says so. If the phone has saved that version's
Windows installer, Update copies it over Wi-Fi. The copy is kept only when `SHA256SUMS.txt` matches the file
and a minisign signature of that sums file checks out. The installer is not opened until the person taps
Update, and it is not run silently. Download release is separate: it fetches that one version from
`https://github.com/Novuchuu/<repo>/releases/` and checks it the same way. Each app sets the public key with
`fuwa_core::release::set_pubkey` (an Ed25519 minisign key, `minisign -G -E`). The private key is not in this
repo. The commands each app adds are in the pull request for 0.5.0.

## Experimental MCP

Desktop only, and off until Settings → Experimental is turned on. The server binds to 127.0.0.1, requires the
per-install token, and exposes the read-only tools the person checked. `ui/McpSettings.svelte` is the section
an app drops into its settings. `fuwa_core::mcp::start()` is what makes it listen while the app is open.

## Checks

```
npm install
npm test            # merge and dates
npm run check       # types
cd rust && cargo test
```
