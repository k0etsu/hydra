//! Updating a release copy of Hydra in place. Windows won't let a running
//! program replace its own files, so it goes in steps:
//!
//! 1. download_update: the release's zip into update/ next to hydra.exe,
//!    checked against the SHA-256 GitHub lists for it, and unpacked there.
//!    Nothing in use changes, so Hydra plays on meanwhile.
//! 2. apply_update: starts a copy of this hydra.exe with --finish-update, and
//!    closes this one. This version's, not the new one's: an older release
//!    might not know how.
//! 3. finish: once this one has exited, sets each old file or folder aside as
//!    <name>.old, moves the new one into its place, and starts the new Hydra.
//!    If anything can't move, everything goes back and the old Hydra starts.
//! 4. clean_up: the next start removes what was set aside.
//!
//! Settings and everything else Hydra keeps are in %APPDATA%\hydra, which
//! an update doesn't touch.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::commands::{arg, AppState};
use crate::ipc::Bridge;

/// Where releases come from, and (for the smoke test) this PC.
const RELEASES: &str = "https://github.com/k0etsu/hydra/releases/download/";
const THIS_PC: &str = "http://127.0.0.1:";

const FINISH: &str = "--finish-update";

/// The folder hydra.exe is in, if it's a release copy (scripts/package.mjs),
/// which has its page and libmpv beside it. A development build updates
/// through git.
fn app_dir() -> Result<PathBuf, String> {
    let dir = std::env::current_exe().map_err(|e| e.to_string())?.parent().ok_or("no folder")?.to_path_buf();
    let release = dir.join("ui").join("index.html").exists() && dir.join("resources").is_dir();
    release.then_some(dir).ok_or_else(|| "Only a release copy of Hydra can update itself".to_string())
}

fn update_dir(app: &Path) -> PathBuf {
    app.join("update")
}

/// Windows' own copy of a program, not one of the same name on PATH (which
/// starts with Hydra's tools folder).
fn system_program(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(root).join("System32").join(name)
}

fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(crate::streamlink::CREATE_NO_WINDOW)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadArgs {
    url: String,
    /// "sha256:<hex>", as GitHub's API gives a release asset's digest.
    digest: String,
    size: u64,
    /// The page's Channel for progress: {downloaded, size}.
    events: u32,
}

/// Downloads and unpacks a release, ready for apply_update.
pub fn download_update(_state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: DownloadArgs = arg(args)?;
    let protocol = if a.url.starts_with(RELEASES) {
        "=https"
    } else if a.url.starts_with(THIS_PC) {
        "=http"
    } else {
        return Err(format!("refusing to download {}", a.url));
    };
    let want = a.digest.strip_prefix("sha256:").filter(|hex| hex.len() == 64).ok_or("the release has no SHA-256")?;
    let app = app_dir()?;
    let dir = update_dir(&app);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Hydra's folder can't be written to: {e}"))?;
    let zip = dir.join("hydra.zip");

    crate::log!("[update] downloading {}", a.url);
    let mut curl = hidden(Command::new(system_program("curl.exe")).args([
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        protocol,
        "--proto-redir",
        protocol,
        "--output",
    ]))
    .arg(&zip)
    .arg(&a.url)
    .stderr(std::process::Stdio::piped())
    .spawn()
    .map_err(|e| format!("couldn't start curl: {e}"))?;
    let finished = loop {
        if let Some(status) = curl.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        let downloaded = std::fs::metadata(&zip).map_or(0, |m| m.len());
        bridge.send_event(a.events, json!({ "downloaded": downloaded, "size": a.size }));
        std::thread::sleep(Duration::from_millis(250));
    };
    if !finished.success() {
        let mut why = String::new();
        if let Some(mut err) = curl.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut err, &mut why);
        }
        return Err(format!("the download failed: {}", why.trim()));
    }

    let got = sha256(&zip)?;
    if !got.eq_ignore_ascii_case(want) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("the download doesn't match its SHA-256 (got {got})"));
    }

    let staging = dir.join("new");
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let out = hidden(Command::new(system_program("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(&staging))
        .output()
        .map_err(|e| format!("couldn't start tar: {e}"))?;
    let _ = std::fs::remove_file(&zip);
    if !out.status.success() {
        return Err(format!("couldn't unpack the update: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let root = unpacked(&staging).ok_or("the update has no hydra.exe")?;
    crate::log!("[update] ready in {}", root.display());
    Ok(Value::Null)
}

/// The unpacked release: the zip holds a hydra folder.
fn unpacked(staging: &Path) -> Option<PathBuf> {
    [staging.join("hydra"), staging.to_path_buf()]
        .into_iter()
        .find(|dir| dir.join("hydra.exe").is_file() && dir.join("ui").join("index.html").is_file())
}

fn sha256(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|e| e.to_string())?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Hands over to a copy of this Hydra, which puts the new one in place once
/// this one has closed.
pub fn apply_update(state: &AppState, bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let app = app_dir()?;
    let root = unpacked(&update_dir(&app).join("new")).ok_or("no update is ready")?;
    let updater = update_dir(&app).join("updater.exe");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::copy(exe, &updater).map_err(|e| format!("couldn't copy Hydra to update it: {e}"))?;
    Command::new(updater)
        .arg(FINISH)
        .arg(std::process::id().to_string())
        .arg(&app)
        .arg(&root)
        .spawn()
        .map_err(|e| format!("couldn't start the update: {e}"))?;
    crate::log!("[update] closing for the update");
    crate::window::window_control(state, bridge, json!({ "action": "close" }))
}

/// Run as `updater.exe --finish-update <pid> <folder> <new version's
/// folder>`: true if it was, and it has done its work.
pub fn finish_if_asked() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some(FINISH) {
        return false;
    }
    let (Some(pid), Some(app), Some(root)) = (args.get(2).and_then(|p| p.parse().ok()), args.get(3), args.get(4)) else {
        return true;
    };
    let app = PathBuf::from(app);
    wait_for_exit(pid);
    let moved = swap_in(Path::new(root), &app);
    match moved {
        Ok(()) => crate::log!("[update] done"),
        Err(e) => crate::log!("[update] failed, keeping the old version: {e}"),
    }
    let _ = Command::new(app.join("hydra.exe")).spawn();
    true
}

fn wait_for_exit(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(process, 30_000);
            let _ = CloseHandle(process);
        }
    }
}

/// Renames, trying again for a while: a program the old Hydra started (a
/// yt-dlp still finishing) can hold a file for a moment after it exits.
fn rename(from: &Path, to: &Path) -> Result<(), String> {
    let until = Instant::now() + if cfg!(test) { Duration::from_secs(1) } else { Duration::from_secs(20) };
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(250)),
            Err(e) => return Err(format!("{} -> {}: {e}", from.display(), to.display())),
        }
    }
}

fn old(app: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let mut name = name.to_os_string();
    name.push(".old");
    app.join(name)
}

/// Puts everything in `root` into `app`, setting what it replaces aside.
/// Undoes what it did if something can't move.
fn swap_in(root: &Path, app: &Path) -> Result<(), String> {
    let names: Vec<_> = std::fs::read_dir(root).map_err(|e| e.to_string())?.filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
    let mut set_aside = Vec::new();
    let mut moved_in = Vec::new();
    let result = (|| {
        for name in &names {
            let (current, aside) = (app.join(name), old(app, name));
            if current.exists() {
                remove(&aside);
                rename(&current, &aside)?;
                set_aside.push(name);
            }
        }
        for name in &names {
            rename(&root.join(name), &app.join(name))?;
            moved_in.push(name);
        }
        Ok(())
    })();
    if result.is_err() {
        for name in moved_in {
            let _ = rename(&app.join(name), &root.join(name));
        }
        for name in set_aside {
            let _ = rename(&old(app, name), &app.join(name));
        }
    }
    result
}

fn remove(path: &Path) {
    let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
}

/// After an update: what it set aside, and the update folder, in the
/// background. The updater that started this Hydra may take a moment to
/// exit and let go of its own file.
pub fn clean_up() {
    let Ok(app) = app_dir() else { return };
    let leftovers = |app: &Path| -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(app) else { return Vec::new() };
        let old = entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".old"));
        old.chain(Some(update_dir(app)).filter(|d| d.exists())).collect()
    };
    if leftovers(&app).is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..40 {
            let left = leftovers(&app);
            if left.is_empty() {
                crate::log!("[update] cleaned up after an update");
                return;
            }
            left.iter().for_each(|p| remove(p));
            std::thread::sleep(Duration::from_millis(250));
        }
        crate::log!("[update] couldn't remove everything an update left");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_in_and_puts_back_on_failure() {
        let base = std::env::temp_dir().join(format!("hydra-update-test-{}", std::process::id()));
        let (app, root) = (base.join("app"), base.join("new"));
        let _ = std::fs::remove_dir_all(&base);
        for dir in [&app, &root] {
            std::fs::create_dir_all(dir.join("ui")).unwrap();
        }
        std::fs::write(app.join("hydra.exe"), "old").unwrap();
        std::fs::write(app.join("ui").join("index.html"), "old").unwrap();
        std::fs::write(root.join("hydra.exe"), "new").unwrap();
        std::fs::write(root.join("ui").join("index.html"), "new").unwrap();
        std::fs::write(root.join("added.txt"), "new").unwrap();

        swap_in(&root, &app).unwrap();
        assert_eq!(std::fs::read_to_string(app.join("hydra.exe")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(app.join("ui").join("index.html")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(app.join("hydra.exe.old")).unwrap(), "old");
        assert!(app.join("added.txt").exists());

        // Something it can't move (a file open in a folder it replaces): all
        // back as it was.
        std::fs::create_dir_all(root.join("ui")).unwrap();
        std::fs::write(root.join("hydra.exe"), "newer").unwrap();
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).share_mode(1).open(app.join("ui").join("index.html")).unwrap()
        };
        assert!(swap_in(&root, &app).is_err());
        drop(held);
        assert_eq!(std::fs::read_to_string(app.join("hydra.exe")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(root.join("hydra.exe")).unwrap(), "newer");
        assert!(root.join("ui").is_dir() && app.join("ui").join("index.html").exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn finds_the_unpacked_release() {
        let base = std::env::temp_dir().join(format!("hydra-unpacked-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("hydra").join("ui")).unwrap();
        assert_eq!(unpacked(&base), None);
        std::fs::write(base.join("hydra").join("hydra.exe"), "").unwrap();
        std::fs::write(base.join("hydra").join("ui").join("index.html"), "").unwrap();
        assert_eq!(unpacked(&base), Some(base.join("hydra")));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
