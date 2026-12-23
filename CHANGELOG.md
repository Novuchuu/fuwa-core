# Changelog

## Unreleased

- Fixed reversed IPv4 addresses in pairing links and subnet discovery on Linux and Android. Discovery now
  listens for replies on each sending socket. The pairing screen also shows the local address for manual entry.
- Android 17 can request local network access when pairing or starting a sync. Apps that share a pairing
  use their own sync ports and reject a different app's data.

- Away folder: always publish this device's sealed file when the folder is on; collect/merge on every sync tick
  even with no LAN peers; desktop keeps debounced publish and a quiet folder pass while the app is open (without phone LAN auto-sync); shared Fuwa root with per-app subfolders (`focus/`, `plan/`, `note/`, `cards/`); legacy
  root blobs migrate into the subfolder when this app's key opens them; clearer Sync page copy; desktop folder
  picker via `@tauri-apps/plugin-dialog`; path validation for writability.
- `away::publish_mine`, `away::foreign_locked_count`, and `sync_away_foreign` for wrong-key hints on the Sync page.
- Away key export codes use Argon2id for new exports; passphrase codes from the Blake2b era still import.

## 0.12.1 (15 December 2026)

- Hub inbox idempotency: processed command ids live in the app's `hub-seen.json` (atomic, last 500), not WebView storage.

## 0.12.0 (15 December 2026)

- Hub command inbox: atomic JSON commands under `<data_home>/fuwa/inbox/<app>/`, shared `today/<app>.json`
  summaries, Rust helpers (`fuwa_core::hub`), TypeScript validate/dispatch (`@fuwa/core/hub`), and
  `ui/HubCommandsSettings.svelte` (per-app opt-out, default on).
- Linux background sync: `syncd::apply_linux_systemd_user` installs a systemd user service and timer for
  `fuwa-syncd`, removed when `pairing/background.json` opts out. The flake exports `homeManagerModules.fuwa-syncd`.

## 0.11.3 (15 December 2026)

- Background sync defaults on for computers that already have paired devices. A missing `background.json` counts
  as on; `{"on":false}` is an explicit opt-out and stays off. Apps call `share::ensure_background_default` at
  startup and after pairing so Windows startup entries and Android alarms match the switch.
- LAN sync on Linux PCs with Docker, libvirt, or Tailscale no longer puts a virtual bridge address in the
  pairing QR code. Discovery probes are sent on each real interface and subnet, sync listens on the app's
  fixed port (with a clear error if that port is taken), and paired devices on different private subnets are
  still accepted when the connection is reachable.
- Paired-device version notices only compare devices running the same Fuwa app. Sync hello messages now
  include the app slug; peers without an app id no longer trigger update prompts.
- The paired-device list is deduplicated by public key on load and when re-pairing, stale entries age out after
  30 days, versions refresh on each contact, and raw ids fall back to readable names like “Device ABCD”.
- `p2p::sync_me_info()` returns `version`, `format`, and `app_id` for the `sync_me` command.
- Sync audit notes for December 2026 (`docs/sync-audit-2026-12-15.md`).

## 0.11.1 (6 December 2026)
- Android background sync can be called from Rust. `setEnabled`, `due` and `clearDue` are static methods. A Kotlin object method that is not static is invisible to that call, and the app closed as soon as it opened.

## 0.11.0 (6 December 2026)
- `fuwa-syncd` does one quiet sync and then exits. It talks only to devices this computer has already paired, on this network, or merges the encrypted folder when that is on and nothing on the network answered. While background sync is off it exits without reading the app's files and without opening a connection. Each try is kept in the sync history on this device. Nothing is uploaded and no notification is shown.
- Windows startup: `apply_windows_startup` registers `fuwa-syncd.exe` beside the app, or `<app> --fuwa-background` when that file is not there, and removes the entry when background sync is turned off. Each app has its own startup value. The installer ships the helper with Tauri's `bundle.externalBin` (sidecar `fuwa-syncd-<target-triple>.exe`). Tauri 2's NSIS bundler places it next to the app exe. The README has the bin, the config and the build step.

## 0.10.0 (6 December 2026)
- A paired device can be reached on the phone's hotspot or over a USB cable. The last address is still tried
  first, then discovery, then an address the person typed, then the usual hotspot and USB gateways.
  A public address is refused, and a connection that is not on this network is dropped. The paired key still has to match.
- Away from home is off until it is turned on. It writes an encrypted file in a folder the person chooses.
  The key stays on the device and is shared only inside a sync that is already encrypted. Fuwa does not upload
  the file and does not pick a server. Pictures still move on the direct link.

## 0.9.0 (6 December 2026)
- One pairing on a computer can be shared by every Fuwa app. An app that already has its own key keeps it, so
  devices it is already paired with still work. A new app with no key yet uses the shared one. Trusted devices
  sync when they can see each other, with no notification and no extra prompt.
- Settings → Sync keeps a short history on this device (a sync, a mismatch, a failure). The notes are not synced
  and not uploaded.
- Background sync is off until it is turned on. Android uses an inexact alarm, about every 30 minutes, and only
  on Wi-Fi, with no notification. The desktop helper `fuwa-syncd` exits immediately while the switch is off, and
  when it is on it only leaves a wake mark. It does not merge and does not open a connection.
- Removing a lost device is remembered. A later introduction cannot put it back; pairing it with a code can.
  The removal spreads to the other paired devices.
- A new phone, after one pairing, can be given the app bundles this computer registered. Nothing is uploaded.

## 0.8.0 (6 December 2026)
- A peer that understands deltas receives only the rows that changed since the shared base. A device that does
  not still gets the whole document. Expanding a delta is the same document as sending it all.
- Pictures and sounds are skipped when the other device already has the same hash, including under another name.
  A transfer that is cut off is kept and continued next time, and one bad file does not throw away the rest of the sync.
- Two devices that both say they can (`compat`) still sync when their save formats differ. Fields a cleaner
  dropped are put back. A device that does not say so still refuses a different format, as before.
- Reconnecting tries the last address for a fraction of a second before asking the network where the device is.

## 0.7.0 (6 December 2026)
- After a sync, both devices compare a fingerprint of the merged data. It travels only inside the encrypted sync,
  and it is not kept in the saved document. When the two sides do not match, this device syncs once more and
  keeps a short note of that on the device (`readNotes`). Nothing is uploaded.
- A large incoming sync (anything removed, or several edits) keeps a local snapshot for ten minutes, separate
  from the daily backups. Settings → Sync and the sync line both offer Undo. The snapshot is not synced.

## 0.6.0 (6 December 2026)
- Many-device merge. Rows that only have `mod` still merge as in 0.5.0, so data saved by the current apps, and a
  device that has not been updated, keep syncing. `touch` stamps the fields an edit really changed with a version
  vector per device, and `bury` leaves a tombstone in the list. A later edit wins because it happened after, not
  because the clock showed a bigger number. A tombstone beats the version it deleted, so the row cannot come back
  when an older copy syncs. `migrateMod` turns a saved `mod` into a version a later edit can be ordered after.
  `alive` hides tombstones. Convergence tests cover 3 to 6 devices.
- An app should keep `_fuwa` on its rows (its `clean` currently drops unknown fields) and bump `SYNC_FORMAT` when
  it starts writing those stamps, so a paired device on the older app waits until it is updated. Until that bump,
  a mixed pair still syncs: the older app drops `_fuwa` and the list merges the old way.

## 0.5.0 (6 December 2026)
- Experimental local MCP server, off unless turned on in settings. It listens on 127.0.0.1 only (never
  `0.0.0.0`), asks for a random per-install token, and has read-only tools for Plan, Cards, Focus and Note.
  The person picks which apps and tools are on. Every call is kept in a local log, and one switch turns it
  off. Nothing is sent to a Fuwa server. Desktop only. `ui/McpSettings.svelte`.
- A PC can update from a paired phone over the same Wi-Fi sync, with no internet, when the phone has saved
  the Windows installer. Otherwise the person can opt in to download that one release from GitHub Releases.
  The file is kept only after a minisign signature of `SHA256SUMS.txt` checks out and the installer matches
  that checksum. It is not opened until they ask, and it is not run silently. An updated PC can also hand a
  checked release APK back to a phone.
- Android: `padForSystemBars()` pads the page by the status bar, the display cutout, the gesture bar and the keyboard.
  targetSdk 37 cannot leave edge-to-edge, and `env(safe-area-inset-*)` is 0 on WebView before 144. Each app calls it
  from `MainActivity`. The bars keep that app's own page colour.
- Opening the Android app no longer aborts when the project path baked in at build time is a Windows path.
  `set_root_from_manifest` reports that updating from source is off, instead of panicking.
- Sync keeps a change made while a sync is under way. Before, an edit made in the second or so between sending
  this device's data and putting the combined result in place was overwritten by that result (on both the device
  that starts a sync and the one that answers). Now it is merged on top and goes over at the next sync.
- The Rust crate version is 0.5.0, the same as the npm package.
- `AppInfo` lists the ports (Focus 47321/47322, Plan 47323/47324, Cards 47325/47326, Note 47331/47332). `SYNC_FORMAT` stays in each app's `lib.rs`.

## 0.4.0 (27 November 2026)
- Pairing through a device you already trust: at pairing and at every sync, paired devices tell each other which
  other devices they're paired with (id, name and public key). A device they don't know yet is added with no code,
  so pairing the tablet with the PC also pairs it with the phone the PC knows. It still has to prove it holds
  that key at every sync. Works the same in every app on fuwa-core.
- Forgetting a device now spreads: a "gone" note (`sync/gone.json`) travels the same way, so every device drops
  it rather than adding it back. Pairing it again with a code is newer than the note, so that wins.
- Paired devices have `since` (when they joined) and `via` (who introduced them, '' when paired with a code).
- A device that was introduced but hasn't heard of this one yet says so ("… doesn't know this device yet. It will
  after it syncs with Desk PC.") instead of "Pair again".
- Tap and hold works on Android phones. A held finger is followed by touch events (Android's web view sends
  `pointercancel` while the finger is still down, which used to stop the hold), the menu opens at 380 ms (just
  before Android's own long-press), and the lift of that finger, or Android's long-press arriving a moment later,
  no longer closes the menu straight away. Once the menu is open the finger doesn't scroll the page.
- `justOpened()`: true for a moment after a hold menu opens. `tests/hold.test.ts`.

## 0.3.0 (27 November 2026)
- `ui/UpdateBanner.svelte`: the small "has a newer version" card from Fuwa Focus, for every app. Shows when a
  paired device has a newer version (Update / Later), when this PC's project folder has a newer build ready
  (Update / Later), or when a paired device is behind (OK).
- `versions.ts`: `newerVersion`, `versionState`, `newestElsewhere`, `olderElsewhere` (still exported from
  `sync.svelte.ts` too), with tests.
- `createSync()` now also returns `appName`.

## 0.2.0 (27 November 2026)
- The Fuwa look, taken from Fuwa Focus 0.5.0: `look/tokens.css` (the four built-in themes and the fonts),
  `look/base.css`, `look/themes.ts` (themes from four colours) and `look/skins.ts`.
- Every theme now has `--danger`, `--rule-strong` and `--soft` (the older name of `--ink-soft`), so core's
  screens look right in Fuwa Focus and Fuwa Note, not just Fuwa Plan.
- Sheets, menus and the Sync page use `--card-solid`, so they aren't see-through where `--card` is.

## 0.1.0 (27 November 2026)
- First version, taken from Fuwa Focus 0.5.0: the data file, daily backups, people's files and Wi-Fi sync
  (Rust), now with each app's own name, version, data format and ports.
- Page side: native calls, saving, three-way merge, sync runner, tap-and-hold menu, Back handling, bottom
  sheet, Sync page, pairing questions, sync toast, dates.
