mod bridge;
mod commands;
mod gpu_video;
mod host;
mod mpv;
mod mpv_gpu;
mod overlay;
mod streamlink;

use std::sync::Arc;

use commands::AppState;

pub fn run() {
    let state = Arc::new(AppState::new());
    // Debug builds point at the Vite dev server (matches the old
    // tauri.conf.json's devUrl); a packaged build would need this to load
    // dist/index.html from disk instead — not wired up yet, since building
    // an installer isn't part of this migration.
    let url = if cfg!(debug_assertions) {
        "http://localhost:1420".to_string()
    } else {
        "http://localhost:1420".to_string()
    };
    if let Err(e) = host::run(url, state) {
        eprintln!("fatal: {e}");
    }
}
