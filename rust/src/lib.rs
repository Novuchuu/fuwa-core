//! Shared native code for the Fuwa apps (Fuwa Focus, Fuwa Note, Fuwa Plan, …).
//!
//! - `state`: the app's saved data, one file that is never left half-written.
//! - `backup`: one backup file a day on the desktop, newest 14 kept.
//! - `mine`: people's own pictures and sounds, kept as files.
//! - `p2p`: pairing and syncing with another device on the same Wi-Fi (Noise + SPAKE2, no server).
//! - `hub`: Hub command inbox and shared `today.json` summaries for the desktop Hub.
//!
//! Each app calls [`configure`] once at start with its own name, version, data format and ports, so two Fuwa
//! apps on one computer never answer each other's sync. [`syncd::run`] is the quiet Windows helper: one pass
//! with paired devices on this network, or the encrypted folder when that is on, then it exits.

use std::sync::OnceLock;

pub mod away;
pub mod backup;
pub mod hub;
pub(crate) mod lan;
pub(crate) mod docmerge;
pub mod mcp;
pub mod mine;
pub mod near;
pub mod p2p;
pub mod release;
pub mod share;
pub mod state;
pub mod syncd;
pub mod update;

/// The folder shared by every Fuwa app on this computer (`…/fuwa`). Settings for the local MCP server
/// and an optional GitHub token live here, not inside one app. None when the home folder isn't known.
pub(crate) fn shared_dir() -> Option<std::path::PathBuf> {
    data_home().map(|d| d.join("fuwa"))
}

/// The folder shared by every Fuwa app on this computer. None when the home folder isn't known.
pub fn shared_folder() -> Option<std::path::PathBuf> {
    shared_dir()
}

pub(crate) fn data_home() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        return std::env::var_os("APPDATA").map(std::path::PathBuf::from);
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join("Library/Application Support"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
            if !x.is_empty() {
                return Some(std::path::PathBuf::from(x));
            }
        }
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
    }
}

/// Who this app is, for syncing and file names. Each app sets this once from its `lib.rs`.
#[derive(Debug, Clone)]
pub struct AppInfo {
    /// The pairing link scheme, `<scheme>://pair?...` (`fuwaplan`).
    pub scheme: &'static str,
    /// The app's slug (`fuwa-plan`): backup file names and the pairing identity.
    pub slug: &'static str,
    /// The app's version, sent with every sync so each side knows who could update.
    pub version: &'static str,
    /// Synced-data shape. Bump it in the app's `lib.rs` (`SYNC_FORMAT`) when that shape changes.
    /// Devices exchange data only when both formats are equal.
    pub format: u64,
    /// TCP port for sync. The UDP port is `discovery_port`.
    /// Focus 47321/47322, Plan 47323/47324, Cards 47325/47326, Note 47331/47332.
    pub tcp_port: u16,
    /// UDP port for finding paired devices on the local network.
    pub discovery_port: u16,
}

static APP: OnceLock<AppInfo> = OnceLock::new();

/// Set this app's details. Call once, before anything else here. Later calls are ignored.
pub fn configure(info: AppInfo) {
    let _ = APP.set(info);
}

/// Version, format, and app slug for the Sync page. Apps can return this from `sync_me`.
pub fn sync_me_info() -> serde_json::Value {
    p2p::sync_me_info()
}

/// This app's details (a test app if `configure` was never called, as in this crate's own tests).
pub fn app() -> &'static AppInfo {
    APP.get_or_init(|| AppInfo {
        scheme: "fuwatest",
        slug: "fuwa-test",
        version: env!("CARGO_PKG_VERSION"),
        format: 1,
        tcp_port: 47391,
        discovery_port: 47392,
    })
}
