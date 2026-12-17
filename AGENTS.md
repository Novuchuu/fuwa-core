# fuwa-core

Shared library for sibling Fuwa apps. See [README.md](README.md) for integration, module locations and ports.

## Verification

- At the root, run `npm ci` and `npm run verify` for type checks, tests and the Android JNI guard.
- In `rust/`, run `cargo +stable test --all-targets`. The Nix sandbox skips pairing tests that need a routable LAN address.
- Check affected apps against this checkout when changing shared interfaces.

## Compatibility and privacy

- Keep user data local. Do not add telemetry, accounts or cloud backends. Restrict peer sync to paired devices and reject public IPs. Keep MCP desktop-only, read-only, disabled by default and bound to `127.0.0.1`.
- Pass snapshots into merges to prevent concurrent edits from changing the input. Preserve `_fuwa` metadata and compatibility with older records. Coordinate version vector changes with each app’s `SYNC_FORMAT`. Record new app ports in the README.
- Keep release downloads opt-in and restricted to the expected Novuchuu repository’s GitHub release assets. Verify both the minisign signature and checksum before accepting installers.
- Rust uses static JNI calls. Keep `BackgroundSync` a Kotlin object with `@JvmStatic` on `setEnabled`, `due` and `clearDue`. Use `padForSystemBars()` for Android cutouts and gestures.
- Stage Windows `fuwa-syncd` before Tauri builds and bundle it via `bundle.externalBin`. Avoid NSIS hooks.

## Library releases

Match versions in `package.json` and `rust/Cargo.toml`, move unreleased notes into a dated `CHANGELOG.md` section and use tags of the form `vX.Y.Z`. App installers and APKs are built separately. Never log or commit signing secrets, private keys, keystores or passwords. Never generate release keys or keystores.
