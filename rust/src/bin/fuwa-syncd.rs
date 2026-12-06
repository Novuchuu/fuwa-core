//! Placeholder binary. Each app ships its own `src-tauri/src/bin/fuwa-syncd.rs` that fills in
//! that app's id and data folder, then calls [`fuwa_core::syncd::run`]. The README has the file.
//! This copy has no app, so it exits without opening a connection and without writing a wake file.

#![cfg_attr(windows, windows_subsystem = "windows")]

fn data_dir() -> Option<std::path::PathBuf> {
    None
}

fn main() {
    std::process::exit(fuwa_core::syncd::run(fuwa_core::syncd::SyncdConfig {
        app_id: "fuwa-core",
        data_dir_resolver: data_dir,
        lists: &[],
    }));
}
