mod bridge;
mod commands;
mod gpu_video;
mod host;
mod mpv;
mod streamlink;

use std::path::PathBuf;
use std::sync::Arc;

use commands::AppState;

pub fn run() {
    let state = Arc::new(AppState::new());
    // Debug builds use the Vite dev server (hot reload); release builds
    // load the built frontend from disk (see host::UI_HOST).
    let ui = if cfg!(debug_assertions) {
        host::Ui::DevServer("http://localhost:1420".to_string())
    } else {
        match ui_dir() {
            Some(dir) => host::Ui::Folder(dir),
            None => {
                eprintln!("fatal: built frontend not found (expected ui/ next to the exe, or the repo's dist/)");
                return;
            }
        }
    };
    if let Err(e) = host::run(ui, state) {
        eprintln!("fatal: {e}");
    }
}

/// `ui/` next to the exe (a packaged build, see scripts/package.mjs), or the
/// repo's `dist/` when running target/release/hydra.exe in place — the same
/// exe-relative-then-source-tree fallback dll_path() in commands.rs uses.
fn ui_dir() -> Option<PathBuf> {
    let exe_ui = std::env::current_exe().ok()?.parent()?.join("ui");
    if exe_ui.join("index.html").exists() {
        return Some(exe_ui);
    }
    let repo_dist = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dist");
    repo_dist.join("index.html").exists().then_some(repo_dist)
}
