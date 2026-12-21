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
    // Before any other thread exists: set_var isn't safe alongside them.
    let bundled_yt_dlp = use_bundled_tools();
    if !webview2_installed() {
        fatal(
            "Hydra needs the Microsoft Edge WebView2 Runtime, which isn't installed on this PC.\n\n\
             Download the Evergreen Runtime from\n\
             https://developer.microsoft.com/microsoft-edge/webview2/\n\
             then start Hydra again.",
        );
        return;
    }
    if let Some(exe) = bundled_yt_dlp {
        std::thread::spawn(move || update_yt_dlp(&exe));
    }
    let state = Arc::new(AppState::new());
    // Debug builds use the Vite dev server (hot reload); release builds
    // load the built frontend from disk (see host::UI_HOST).
    let ui = if cfg!(debug_assertions) {
        host::Ui::DevServer("http://localhost:1420".to_string())
    } else {
        match ui_dir() {
            Some(dir) => host::Ui::Folder(dir),
            None => {
                fatal("Hydra's ui folder is missing. Reinstall or re-extract Hydra so ui/ sits next to hydra.exe.");
                return;
            }
        }
    };
    if let Err(e) = host::run(ui, state) {
        fatal(&format!("Hydra couldn't start: {e}"));
    }
}

/// Release builds have no console, so errors that stop Hydra also get a
/// message box.
fn fatal(message: &str) {
    eprintln!("fatal: {message}");
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let text = windows::core::HSTRING::from(message);
    unsafe { MessageBoxW(None, &text, windows::core::w!("Hydra"), MB_OK | MB_ICONERROR) };
}

fn webview2_installed() -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString;
    let mut version = windows::core::PWSTR::null();
    let found = unsafe { GetAvailableCoreWebView2BrowserVersionString(windows::core::PCWSTR::null(), &mut version) }.is_ok()
        && !version.is_null();
    if !version.is_null() {
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(version.0 as *const _)) };
    }
    found
}

/// The tools/ folder release builds ship (scripts/fetch-tools.mjs):
/// streamlink, yt-dlp and Deno, which yt-dlp runs for YouTube. Put first
/// on this process's PATH, so they're what streamlink.rs, mpv's ytdl hook
/// and yt-dlp itself find; anything installed on the PC is the fallback.
/// Returns the bundled yt-dlp, if there is one.
fn use_bundled_tools() -> Option<PathBuf> {
    let exe_tools = std::env::current_exe().ok()?.parent()?.join("tools");
    let dev_tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools");
    let tools = [exe_tools, dev_tools].into_iter().find(|d| d.is_dir())?;
    let mut path = vec![tools.clone(), tools.join("streamlink").join("bin")];
    if let Some(existing) = std::env::var_os("PATH") {
        path.extend(std::env::split_paths(&existing));
    }
    if let Ok(joined) = std::env::join_paths(path) {
        std::env::set_var("PATH", joined);
    }
    let yt_dlp = tools.join("yt-dlp.exe");
    yt_dlp.exists().then_some(yt_dlp)
}

/// YouTube changes often break older yt-dlp versions, so the bundled copy
/// updates itself (in place, from yt-dlp's official releases) at most once a
/// day, in the background.
fn update_yt_dlp(exe: &std::path::Path) {
    let Ok(dir) = commands::data_dir() else { return };
    let stamp = dir.join("yt-dlp-updated");
    let fresh = std::fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < std::time::Duration::from_secs(24 * 60 * 60));
    if fresh {
        return;
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("-U");
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    match cmd.output() {
        Ok(out) if out.status.success() => {
            eprintln!("[yt-dlp] {}", String::from_utf8_lossy(&out.stdout).trim());
            let _ = std::fs::write(&stamp, "");
        }
        Ok(out) => eprintln!("[yt-dlp] update failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
        Err(e) => eprintln!("[yt-dlp] update failed to start: {e}"),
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
