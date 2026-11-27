# Changelog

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
