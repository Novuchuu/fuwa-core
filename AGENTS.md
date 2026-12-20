# fuwa-core — agent orientation

## What this repo is

**fuwa-core** is shared library code for [Fuwa](https://github.com/Novuchuu): Novu’s local-first, anime-styled productivity suite (Rust + SvelteKit + Tauri 2 on Windows and Android). Fuwa Focus, Fuwa Note, Fuwa Plan, Fuwa Cards, and future apps all depend on this folder as a sibling checkout (`Documents/fuwa-core` next to each app). The library holds the Fuwa look, saving, merge/sync UI, pairing, backups, release verification, and optional local MCP—not a shippable app binary.

Fuwa is fully local. The network is only used to sync between the owner’s own devices (same Wi‑Fi / USB / hotspot) or, when the person opts in, to download a specific release from GitHub Releases. Never add telemetry, cloud backends, accounts, or “phone home” behavior in this repo.

Consumer apps (not this repo) add Tauri shells, app-specific data, and `fuwa-dev` release tooling. **fuwa-dev** (`Novuchuu/fuwa-dev`) drives desktop installers, Android APKs, signing, and `make-release` on Novu’s PC. **This repo** is consumed via path aliases and `path = "../../../fuwa-core/rust"` in each app.

## Architecture map

```
fuwa-core/
├── rust/                    # Crate `fuwa-core` (lib name `fuwa_core`)
│   ├── Cargo.toml           # Version must match package.json
│   └── src/
│       ├── lib.rs           # AppInfo, configure(), module exports
│       ├── state.rs         # Atomic data file writes
│       ├── backup.rs        # Daily backups, 14 kept
│       ├── mine.rs          # Content-addressed media files
│       ├── p2p.rs           # Pairing + Wi‑Fi sync (Noise + SPAKE2)
│       ├── share.rs         # Shared pairing across apps on one PC
│       ├── near.rs          # Hotspot / USB / LAN reachability
│       ├── away.rs          # Optional encrypted “away” folder sync
│       ├── syncd.rs         # Windows one-shot background helper
│       ├── release.rs       # minisign + SHA256SUMS verification
│       ├── update.rs          # PC update paths from paired devices
│       ├── mcp.rs             # Local read-only MCP (127.0.0.1)
│       └── bin/               # fuwa-syncd, fuwa-mcp (built from apps too)
├── src/                     # TypeScript + Svelte 5 (imported as @fuwa/core/…)
│   ├── native.ts            # Tauri IPC surface (no-op in browser)
│   ├── saver.svelte.ts      # Batched save → native or localStorage
│   ├── merge.ts             # Three-way merge + version vectors
│   ├── sync.svelte.ts       # Sync orchestration, undo, history
│   ├── look/                # tokens.css, base.css, themes.ts, skins.ts
│   ├── ui/                  # Sheet, SyncPage, PairAsk, McpSettings, …
│   └── …
├── android/src/main/java/app/fuwa/core/
│   ├── BackgroundSync.kt    # Wi‑Fi alarm; JNI-called static methods
│   ├── LocalNetworkPermission.kt  # Android 17+ local network permission for foreground pairing and sync
│   └── SystemBars.kt        # Edge-to-edge padding for WebView
├── tests/                   # Vitest (merge, sync, dates, …)
├── scripts/
│   └── background-sync-jni.mjs  # Guard: @JvmStatic on JNI entry points
├── .github/workflows/ci.yml
├── package.json             # @fuwa/core npm metadata + scripts
├── README.md                # Integration guide for app repos
└── CHANGELOG.md
```

**How apps wire this in** (details in `README.md`):

| Layer | App repo |
| --- | --- |
| Frontend | `kit.alias['@fuwa/core'] → ../../fuwa-core/src` |
| Rust | `fuwa-core = { path = "../../../fuwa-core/rust" }` |
| Android | Extra `java.srcDir` pointing at `fuwa-core/android/…` |

Each app calls `fuwa_core::configure(AppInfo { … })` once with its own scheme, slug, ports, and `SYNC_FORMAT` (defined in the app’s `lib.rs`, not here). Port table lives in `README.md`.

## Commands

Run from the **fuwa-core** root unless noted.

| Command | What it does |
| --- | --- |
| `npm ci` | Install dev deps (Vitest, svelte-check, peer Tauri/Svelte stubs). |
| `npm run check` | `svelte-check` — TypeScript + Svelte types. |
| `npm test` | `vitest run` — merge, dates, sync helpers, etc. |
| `npm run verify` | `check` + `test` + `node scripts/background-sync-jni.mjs`. |
| `cd rust && cargo test` | Rust unit/integration tests for the crate. |

**CI** (`.github/workflows/ci.yml`, on every PR and push to `main`): `npm ci` → `npm run verify` → `cargo +stable test --all-targets` in `rust/`. No Tauri or Android build in this repo.

**Cloud agent setup** (`.cursor/environment.json`): `npm ci` and Rust stable via rustup.

**Not in this repo** — each Fuwa app repo typically has scripts such as `tauri dev`, `tauri build`, `tauri android dev/build`, and `build:syncd` (stage `fuwa-syncd` before desktop release). Run those in the app after changing shared code here.

## Nix / Linux

This repo ships a root `flake.nix` (input: `nixpkgs` `nixos-unstable`) for NixOS and Linux desktop builds. Enable flakes (`nix-command` + `flakes` in `nix.conf`).

| Flake output | Attribute | Purpose |
| --- | --- | --- |
| Package | `packages.<system>.fuwa-syncd` (also `default`) | Background sync sidecar binary from `rust/` |
| Check | `checks.<system>.cargo-test` | `cargo test --lib --bins` in the Nix sandbox |
| Dev shell | `devShells.<system>.default` | Rust (edition 2024), Node 22 + npm, shared Tauri Linux native deps |
| Lib | `lib.tauriLinuxDeps pkgs` | `webkitgtk_4_1`, `libsoup_3`, `gtk3`, … for app flakes |
| Lib | `lib.flakeSource` | Filtered repo tree for the sibling `../fuwa-core` layout |
| Lib | `lib.version` | Crate version string aligned with `package.json` |

Verify locally:

```bash
nix flake check
nix build .#fuwa-syncd
```

**Checks vs CI:** `checks.*.cargo-test` skips ten `p2p` tests that need a routable LAN address for pairing QR codes (Nix builders often have loopback only). GitHub Actions `cargo test --all-targets` still runs the full suite. No tests need a display or the public internet.

**App flakes (phase 2)** should add this repo as an input, for example `inputs.fuwa-core.url = "github:Novuchuu/fuwa-core"` (private repos need `access-tokens` in `nix.settings` or `git+ssh` URLs). During the app build, copy or symlink `${fuwa-core.lib.flakeSource}` next to the app source so existing `path = "../../../fuwa-core/rust"` and `kit.alias['@fuwa/core']` layouts still work. Stage the sidecar from `fuwa-core.packages.${system}.fuwa-syncd` for Tauri `externalBin` (e.g. `fuwa-syncd-<rustc-host-triple>`).

`aarch64-linux` uses the same attribute names; build on an AArch64 machine or add cross-compilation in the app flake later.

## Release

### This library (fuwa-core)

1. Bump **both** `package.json` `"version"` and `rust/Cargo.toml` `version` to the same value (they have stayed aligned since 0.5.0).
2. Add a dated section under `CHANGELOG.md` (and clear `## Unreleased` when shipping).
3. Tag `vX.Y.Z` on this repo when maintainers cut a library release (apps pin or path-depend on the sibling folder).

There is no installer or APK built from **fuwa-core** alone.

### Fuwa apps (fuwa-plan, fuwa-focus, … via fuwa-dev)

Release builds and signing happen on Novu’s PC using **fuwa-dev** `make-release`, not in CI here.

- Version bumps: app `package.json`, `src-tauri/Cargo.toml`, `tauri.conf.json` / Android version fields (per app; see that repo’s docs).
- **whatsNew** / user-facing notes: per app release flow in fuwa-dev.
- Git tag format: **`vX.Y.Z`** on the app repository.
- Artifacts include installers/APKs; **`SHA256SUMS.txt`** is distributed with a **minisign** signature (`SHA256SUMS.txt.minisig`). Verification logic lives in `rust/src/release.rs`; apps call `fuwa_core::release::set_pubkey` with the Ed25519 public key (`minisign -G -E`).

**Never** commit or print private minisign keys, Android keystores, keystore passwords, or signing secrets. **Never** create a new Android keystore in automation.

## Conventions

**Code style**

- TypeScript: `strict`, `noUnusedLocals`, `verbatimModuleSyntax` (`tsconfig.json`). Svelte 5 runes (`$state`, etc.) in `.svelte.ts` modules.
- Rust: edition **2024**, crate modules documented in `lib.rs`; prefer existing patterns in `p2p.rs` / `merge.ts` for sync semantics.
- Kotlin: `BackgroundSync` stays a Kotlin `object`; methods called from Rust **must** be `@JvmStatic`.

**Commits and PRs**

- Recent history mixes full-sentence subjects (`Make Android background sync callable from Rust.`) with conventional prefixes (`fix(android): …`, `docs(core): …`, `test(p2p): …`, `chore(fuwa-core): …`).
- PR titles often describe the user-visible change; merge commits reference `#NN`.
- Keep PRs focused; CI must pass `npm run verify` and `cargo test`.

**Guards and invariants**

| Guard | Protects |
| --- | --- |
| `scripts/background-sync-jni.mjs` | `setEnabled`, `due`, `clearDue` remain `@JvmStatic` so JNI `GetStaticMethodID` does not crash Android at launch. |
| `release.rs` tests | GitHub download URLs restricted to `Novuchuu/<app>` release assets; checksum + minisign required before keeping installers. |
| `p2p.rs` | Public IPs refused; sync only with saved pairing keys. Tailscale IPv4 is a separate, per-app, per-peer opt-in for manual data sync only. |
| `sync.svelte.ts` / docs | Pass **snapshots** into merge, not live `$state`, to avoid races during sync. |

**Gotchas**

- `SYNC_FORMAT` and per-app TCP/discovery ports are owned by each app’s `lib.rs`—update `README.md` port table when adding an app.
- Bumping merge format: apps should keep `_fuwa` on rows and bump `SYNC_FORMAT` when enabling version vectors; mixed old/new pairs have documented fallback in `CHANGELOG.md`.
- MCP is experimental, desktop-only, **127.0.0.1**, read-only, off by default.
- Android WebView: `padForSystemBars()` is required for cutouts/gesture bar; `env(safe-area-inset-*)` is unreliable before Chromium 144.
- Windows `fuwa-syncd`: ship via Tauri `bundle.externalBin`, not NSIS hooks; build and stage before `tauri build` (see `README.md`).

When commands, layout, or integration steps change, update **this file** and `README.md` together.
