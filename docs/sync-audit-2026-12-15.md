# Fuwa sync audit — 15 December 2026

Audit of [Novuchuu/fuwa-core#19](https://github.com/Novuchuu/fuwa-core/issues/19) (umbrella sync plan) against the four public consumer apps. Child issues #18, #20–#26, #28–#35 shipped in fuwa-core PRs #37–#43 (Dec 2026) with follow-ups in #47–#49. This pass adds **background sync on by default** for paired devices (fuwa-core + app PRs in this branch).

**Hard rule (unchanged):** sync only between the owner’s already-paired devices, end-to-end encrypted (Noise + SPAKE2), no Fuwa server, no telemetry.

## fuwa-core pin per app

| App | App version | JS (`@fuwa/core` alias) | Rust (`fuwa-core` path) | Nix `flake.lock` fuwa-core rev (when set) |
| --- | --- | --- | --- | --- |
| [fuwa-focus](https://github.com/Novuchuu/fuwa-focus) | 0.10.3 | `../../fuwa-core/src` — `app/svelte.config.js` | `../../../fuwa-core/rust` — `app/src-tauri/Cargo.toml` (no crate version field) | `3054a11a8a09e010b7ce8c120cbfd951d538e1aa` |
| [fuwa-note](https://github.com/Novuchuu/fuwa-note) | 0.4.1 | `../../fuwa-core/src` | path only — `app/src-tauri/Cargo.toml` | `815178ea2094b102a9e01d9c49778f1d31b7e362` |
| [fuwa-plan](https://github.com/Novuchuu/fuwa-plan) | 0.4.1 | `../../fuwa-core/src` | path + comment “0.11.0” — `app/src-tauri/Cargo.toml` | `815178ea…` (same as Note) |
| [fuwa-cards](https://github.com/Novuchuu/Fuwa-card) | 0.7.0 | `../../fuwa-core/src` + `scripts/link-core.mjs` | path `0.11.2` — `app/src-tauri/Cargo.toml` | `12a4f8d3b85b499b72f128e2598357096789f077` |

Local sibling checkout used for this audit: **@fuwa/core 0.11.2**. All four apps expect `../fuwa-core` next to the app repo in development; production builds pin via path + optional Nix input (revs differ across apps).

## Summary matrix

Legend: **Live** = wired end-to-end for that app; **Partly** = implemented in core or partially in app; **Missing** = not present or not hooked up.

| Feature (child issue) | Focus | Note | Plan | Cards |
| --- | --- | --- | --- | --- |
| Multi-device convergence tests (#20) | Live | Live | Live | Live |
| Version vectors + tombstones in app merge (#21) | Live (`SYNC_FORMAT` 5, `stamps.ts`, `merge3`) | Partly (`SYNC_FORMAT` 2, wall-time fallback in `sync.ts`) | Live (`SYNC_FORMAT` 4, `plan.ts`) | Live (`SYNC_FORMAT` 7, `stamp.ts`) |
| Data checks after sync (#33) | Live (`syncCheck`, custom `syncRun.svelte.ts`) | Live (`createSync`) | Live (`createSync`) | Live (`createSync`) |
| Undo a large sync (#34) | Live (custom undo in `syncRun.svelte.ts`) | Live (`createSync`) | Live (`createSync`) | Live (`createSync`) |
| Delta sync (#22) | Live (`buildDelta` in `syncRun.svelte.ts`) | Live (`createSync`) | Live (`createSync`) | Live (`createSync`) |
| Media / content-addressed sync (#23) | Live (`mine_*` + `mine.svelte.ts`) | Live (`mine_*`, photo keys in doc) | Partly (P2P `media_dir`, no `mine_*` UI commands) | Partly (inline `media[]` base64 in JSON; `p2p::finish` media dir) |
| Sync across app versions (#25) | Live | Live | Live | Live |
| Faster reconnect / remembered addresses (#35) | Live | Live | Live | Live |
| Pair once for every app (#24) | Live (`share::*` in `sync.rs`) | Live | Live | Live |
| Sync status & history UI (#28) | Partly (custom `SyncPage.svelte` + hybrid history) | Live (core `SyncPage`) | Live | Live |
| Background sync Windows (`fuwa-syncd`) (#26) | Live | Live | Live | Live |
| Background sync Android (#18) | Live (JNI + page bridge) | Live (WebView `FuwaBackground`) | Live (JNI → `MainActivity`) | Live (JNI + `sync_android_due`) |
| Remove lost device (#31) | Live | Live | Live | Live |
| New-phone setup / bundle (#32) | Live | Live | Live | Live |
| Hotspot / USB (`near`) (#29) | Live | Live | Live | Live |
| Encrypted away-from-home folder (#30) | Partly (`sync_away` reads `away.path` file vs `away::folder` elsewhere) | Live | Live | Live |

### #19 top-level requirements

| Requirement | Focus | Note | Plan | Cards |
| --- | --- | --- | --- | --- |
| Many devices converge (no lost edits) | Live | Partly (older format 2 pairs) | Live | Live |
| Sync without opening the app (default when paired) | Live after default-ON PR | Live after default-ON PR | Live after default-ON PR | Live after default-ON PR |
| Local-first / paired-only / E2E | Live | Live | Live | Live |

## Per-app notes

### fuwa-focus

- **Identity:** `fuwafocus`, TCP 47321 / discovery 47322 — `app/src-tauri/src/lib.rs`.
- **Orchestration:** Custom `app/src/lib/syncRun.svelte.ts` (not `createSync`); core `SyncPage` only in onboarding (`Onboarding.svelte`).
- **Background:** `fuwa-syncd` staged (`package.json` `build:syncd`), `externalBin`, `sync_set_background` + `apply_windows_startup` — `app/src-tauri/src/sync.rs`. Android JNI `BackgroundSync` + `__fuwaBackgroundSync` on the page.
- **Outliers:** Richest first-sync flows (habit combine sheets); explicit delta layer; local Settings sync UI fork.

### fuwa-note

- **Identity:** `fuwanote`, ports 47331/47332 — `lib.rs`.
- **Orchestration:** `createSync` in `syncRun.svelte.ts`; core `SyncPage` in Settings/onboarding.
- **Background:** Same Windows/Android pattern; `apply_startup` runs from `start()` after `ensure_background_default` (this audit PR).
- **Gap:** `SYNC_FORMAT` 2 — merge still has pre–version-vector fallback (`app/src/lib/sync.ts`); bumping format in a future release would align with #21 fully.

### fuwa-plan

- **Identity:** `com.novuchuu.fuwaplan`, ports 47323/47324 — `syncd_app.rs`.
- **Orchestration:** `createSync` as `S` in `store.svelte.ts`; core `SyncPage` in Hello/Settings.
- **Media:** Host/finish use `mine::FOLDER` on disk but no dedicated mine Tauri commands (acceptable for plan data shape).

### fuwa-cards (repo folder `Fuwa-card`)

- **Identity:** `fuwacards`, ports 47325/47326 — `lib.rs`.
- **Orchestration:** `createSync` in `store.svelte.ts`; `scripts/guard.mjs` enforces syncd/background JNI wiring.
- **Media:** Large assets live in document `media[]` as base64; resumable mine pipeline is lighter than Focus/Note.

## Core library coverage

Shared behavior lives in fuwa-core: `src/merge.ts`, `src/sync.svelte.ts`, `src/delta.ts`, `rust/p2p.rs`, `share.rs`, `near.rs`, `away.rs`, `mine.rs`, `syncd.rs`, tests under `tests/converge.test.ts` and `rust/` p2p tests. Apps supply `SYNC_FORMAT`, ports, list names, and `merge`/`clean` adapters.

## Background sync default (Part B)

Previously `share::background_enabled` was false until `background.json` contained `{"on":true}` (PR #40). **Now:**

- No `pairing/background.json` + at least one shared peer → **on** (lazy read; `ensure_background_default` persists `{"on":true}` at startup/after pair).
- `{"on":false}` → explicit opt-out, stays off.
- UI copy updated in core `SyncPage.svelte` and fuwa-focus’s local Sync page.

Apps call `fuwa_core::share::ensure_background_default` and re-apply Windows/Android scheduling when pairing completes. See `rust/src/share.rs` and per-app `sync.rs` in the companion app PRs.

## App follow-ups

| Repo | Follow-up |
| --- | --- |
| fuwa-note | Bump `SYNC_FORMAT` and drop wall-time-only merge path when ready to require `_fuwa` on all rows (#21). |
| fuwa-plan | Optional: expose `mine_*` commands if plan gains binary attachments outside JSON. |
| fuwa-cards | Consider migrating large `media[]` blobs to content-addressed `mine` storage (#23) for resumable transfers. |
| fuwa-focus | Align `sync_away` with `away::folder` like other apps (read path today differs in `sync.rs`). |
| All apps | Refresh Nix `flake.lock` fuwa-core revs to a common tag after the next library release. |

No additional app-side work is required for **default background sync** beyond the PRs opened with this audit.

## Suggested follow-up issues

1. **fuwa-note** — Bump `SYNC_FORMAT` to version-vector layout and migration for existing installs (complete #21 for Note).
2. **fuwa-cards** — Move inline base64 `media[]` to `mine` content-addressed files with resumable sync (#23).
3. **fuwa-plan** — Document or add mine commands if file attachments are added to plans.
4. **fuwa-focus** — Unify away-folder path handling with `away::folder` (#30 parity).
5. **fuwa-focus** — Consider adopting core `createSync` + `SyncPage` to reduce duplicate sync UI/history code (#28 maintainability).
6. **fuwa-core** — Linux desktop: document or ship a user-level timer for `fuwa-syncd` on login (Windows has Run key; Linux is manual today).
7. **All consumer apps** — Align Nix flake `fuwa-core` input revisions after cut of library **0.11.3+**.