# fuwa-core

Shared code for the Fuwa apps (Fuwa Focus, Fuwa Note, Fuwa Plan, and the next ones), so a fix lands in every
app at once. Fuwa Plan is the first app built on it; Focus and Note still carry their own copies and move over
later.

| Part | What it is |
| --- | --- |
| `rust/` (crate `fuwa-core`) | Native code without Tauri: `state` (the data file, never half-written), `backup` (one file a day, 14 kept), `mine` (people's own files), `p2p` (pairing and Wi-Fi sync: Noise + SPAKE2, no server). Each app calls `fuwa_core::configure(AppInfo { … })` once with its name, version, data format and its own ports. 19 tests. |
| `src/native.ts` | The page's side of the native calls (notifications, data file, backups, buzz, clipboard, sync). Does nothing in a plain browser. |
| `src/saver.svelte.ts` | Saving in batches (`save()`, `saveNow()`), to the data file in the app or localStorage in a browser. |
| `src/merge.ts` | Three-way merge for sync: lists matched by id, fields compared one by one, newer `mod` wins a clash. |
| `src/sync.svelte.ts` | Running syncs: auto sync on phones, answering other devices, pairing questions, versions, "Update from the PC". |
| `src/hold.svelte.ts`, `src/ui/HoldMenu.svelte` | Tap to open, press and hold (or right-click) for quick actions. |
| `src/back.svelte.ts` | The phone's Back gesture closes the newest sheet or menu first. |
| `src/ui/Sheet.svelte` | A sheet that slides up from the bottom. |
| `src/ui/SyncPage.svelte`, `PairAsk.svelte`, `SyncToast.svelte` | Settings → Sync, the pairing questions, and the "Synced with …" line. |
| `src/dates.ts` | Plain local days ("2026-11-27"), clock times, weeks. |

## Using it in an app

The app's folder sits next to this one (`Documents\fuwa-plan` and `Documents\fuwa-core`).

- **Page**: `svelte.config.js` has `kit.alias: { '@fuwa/core': '../../fuwa-core/src' }`, and `vite.config.js` has
  `resolve.dedupe` for `svelte` and the `@tauri-apps/*` packages (this folder needs no `npm install` of its own
  for the app to build). Import as `@fuwa/core/native`, `@fuwa/core/ui/Sheet.svelte`, …
- **Native**: `src-tauri/Cargo.toml` has `fuwa-core = { path = "../../../fuwa-core/rust" }`; the app's `lib.rs`
  keeps thin `#[tauri::command]`s that call it (see Fuwa Plan's `lib.rs` and `sync.rs`).
- Colours come from the app's CSS variables: `--bg`, `--card`, `--ink`, `--soft`, `--rule`, `--accent-soft`, `--danger`.

## Ports

Every app has its own pair, so two Fuwa apps on one device never fight over a port: Focus 47321/47322, Plan
47323/47324, Note 47331/47332 (Note still has its own copy of the sync code). Pick the next free pair for a new app
and add it here.

## Checks

```
npm install
npm test            # merge and dates
npm run check       # types
cd rust && cargo test
```
