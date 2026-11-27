# Changelog

## Unreleased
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
