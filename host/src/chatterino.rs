//! A Twitch channel's chat in Chatterino (useChatterino.ts). Chatterino
//! takes no orders while it runs, except from its browser extension, so: if
//! it isn't running, it starts with the channel's tab; if it is, Hydra sends
//! the extension's message, which switches a /watching split to the channel.
//! Stopping sends it an empty channel name, which a Chatterino that knows to
//! empties /watching; 2.5.6 accepts it and changes nothing.
//!
//! The chat panel (T) is a split that Chatterino puts in Hydra's window, as
//! a child window where the page leaves a see-through hole. Builds that know
//! the extension's `popup` message with a parentWindowId do that, then say so
//! with a WM_COPYDATA (window.rs); Hydra moves it from then on, and changes
//! its channel with the WM_COPYDATA that Chatterino's embed mode takes.
//!
//! A YouTube channel's chat comes from Hydra's Chatterino plugin
//! (chatterino-plugin/), which fills the split named YOUTUBE_SPLIT with the
//! chat of what Hydra writes to its data/watch.json. Chatterino only embeds
//! Twitch channels, so that's a Twitch name, one that no channel should have.
//! Hydra puts the plugin in Chatterino's Plugins folder itself; turning it on
//! is up to the user.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, IsChild, IsWindow, SendMessageTimeoutW, SetWindowPos, GA_PARENT, SMTO_ABORTIFHUNG,
    SWP_ASYNCWINDOWPOS, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    WM_COPYDATA,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

use crate::commands::{arg, AppState};
use crate::ipc::Bridge;
use crate::streamlink::CREATE_NO_WINDOW;
use crate::window;

// Chatterino's browser extension: its exe passes on what this sends.
const EXTENSION: &str = "chrome-extension://glknmaideaikkmemifbfkhnomoknepka/";

#[derive(Deserialize)]
struct OpenArgs {
    channel: String,
}

/// "started" (Chatterino with the channel's tab) or "watching" (sent to the
/// /watching split of the Chatterino that's running).
pub fn open_chatterino(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: OpenArgs = arg(args)?;
    if !is_login(&a.channel) {
        return Err(format!("not a Twitch channel: {}", a.channel));
    }
    let exe = find_exe()?;
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !is_running(&name) {
        Command::new(&exe)
            .args(["--activate", &format!("t:{}", a.channel)])
            .spawn()
            .map_err(|e| format!("couldn't start Chatterino: {e}"))?;
        return Ok(json!("started"));
    }
    select(&exe, &a.channel)?;
    Ok(json!("watching"))
}

/// Empties the /watching split of the Chatterino that's running, if one is.
pub fn clear_chatterino(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let exe = find_exe()?;
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if is_running(&name) {
        select(&exe, "")?;
    }
    Ok(Value::Null)
}

// The chat panel's window, once Chatterino has said which it is.
static PANEL: AtomicIsize = AtomicIsize::new(0);
// Only while asking for one, so no other window can claim to be it.
static EXPECTING: AtomicBool = AtomicBool::new(false);
// Where the page wants it, in client pixels: None while it's hidden.
static PLACE: Mutex<Option<Place>> = Mutex::new(None);
// What was last done to which panel window, so the same place isn't applied
// again each time the window moves.
static APPLIED: Mutex<Option<(isize, Option<Place>)>> = Mutex::new(None);
// One show_chatterino_panel at a time, so a second waits for the first's window.
static SHOWING: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
struct Place {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Place {
    fn is_sane(&self) -> bool {
        const MAX: i32 = 1 << 14;
        (1..=MAX).contains(&self.width)
            && (1..=MAX).contains(&self.height)
            && self.x.unsigned_abs() <= MAX as u32
            && self.y.unsigned_abs() <= MAX as u32
    }
}

const YOUTUBE_SPLIT: &str = "hydra_youtube_chat";
const PLUGIN_DIR: &str = "hydra-youtube-chat";
const PLUGIN_FILES: [(&str, &str); 2] = [
    ("info.json", include_str!("../../chatterino-plugin/info.json")),
    ("init.lua", include_str!("../../chatterino-plugin/init.lua")),
];
const COPY_PLUGIN: &str = r"copy the chatterino\hydra-youtube-chat folder from Hydra's folder into Chatterino's Plugins folder";

#[derive(Deserialize)]
struct PanelArgs {
    channel: String,
    // YouTube's: the channel's live page.
    url: Option<String>,
}

/// The chat panel shows `channel`, a Twitch login, or with `url` a YouTube
/// page's chat that `channel` names: Chatterino's split, put in the window
/// the first time (starting Chatterino if it isn't running).
pub fn show_chatterino_panel(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: PanelArgs = arg(args)?;
    let watch = if let Some(url) = a.url {
        if !is_youtube_page(&url) || !is_label(&a.channel) {
            return Err("not a YouTube page".into());
        }
        Some(json!({ "split": YOUTUBE_SPLIT, "page": url, "name": a.channel }))
    } else if is_login(&a.channel) {
        None
    } else {
        return Err(format!("not a Twitch channel: {}", a.channel));
    };
    let channel = if watch.is_some() { YOUTUBE_SPLIT } else { &a.channel };
    let _one = SHOWING.lock().unwrap_or_else(|e| e.into_inner());
    // A Twitch channel's chat doesn't need the plugin, only that it stops.
    let mut notice = None;
    if watch.is_some() {
        notice = ensure_plugin()?;
        tell_plugin(watch)?;
    } else {
        let _ = tell_plugin(None);
    }
    let shown = json!({ "notice": notice });
    let parent = window::main()?;
    if let Some(panel) = panel(parent) {
        return set_channel(panel, channel).map(|_| shown);
    }
    let exe = find_exe()?;
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let started = !is_running(&name);
    if started {
        Command::new(&exe).spawn().map_err(|e| format!("couldn't start Chatterino: {e}"))?;
    }
    // A Chatterino that's starting drops messages until it listens, so this
    // asks again every 2 s.
    let deadline = Instant::now() + Duration::from_secs(if started { 30 } else { 6 });
    EXPECTING.store(true, Ordering::Release);
    let embedded = (|| {
        while Instant::now() < deadline {
            if is_running(&name) {
                let mut message = json!({
                    "action": "popup",
                    "type": "twitch",
                    "name": channel,
                    "parentWindowId": (parent.0 as usize).to_string(),
                });
                if let Some(p) = *PLACE.lock().unwrap() {
                    message["bounds"] = json!({ "x": p.x, "y": p.y, "width": p.width, "height": p.height });
                }
                send(&exe, &message)?;
            }
            let ask_again = Instant::now() + Duration::from_secs(2);
            while Instant::now() < ask_again {
                if panel(parent).is_some() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Err("Chatterino didn't put its chat in Hydra's window. That takes a Chatterino build that can embed a split".to_string())
    })();
    EXPECTING.store(false, Ordering::Release);
    embedded.map(|_| shown)
}

#[derive(Deserialize)]
struct PlaceArgs {
    place: Option<Place>,
}

/// Where the chat panel goes, or null to hide it.
pub fn place_chatterino_panel(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: PlaceArgs = arg(args)?;
    if a.place.is_some_and(|p| !p.is_sane()) {
        return Err("bad place".into());
    }
    *PLACE.lock().unwrap() = a.place;
    if let Some(panel) = panel(window::main()?) {
        apply_place(panel);
    }
    Ok(Value::Null)
}

/// Takes the chat panel out of the window.
pub fn close_chatterino_panel(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let _ = tell_plugin(None);
    let parent = window::main()?;
    let Some(panel) = panel(parent) else { return Ok(Value::Null) };
    PANEL.store(0, Ordering::Release);
    *APPLIED.lock().unwrap() = None;
    unsafe {
        let _ = SetWindowPos(panel, None, 0, 0, 0, 0, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW);
    }
    let exe = find_exe()?;
    send(&exe, &json!({ "action": "close-popup", "parentWindowId": (parent.0 as usize).to_string() }))?;
    Ok(Value::Null)
}

/// Chatterino's word that `child` is the split it put in `parent` (window.rs).
pub fn panel_created(parent: HWND, child: HWND) {
    if !EXPECTING.load(Ordering::Acquire) || unsafe { GetAncestor(child, GA_PARENT) } != parent {
        return;
    }
    PANEL.store(child.0 as isize, Ordering::Release);
    apply_place(child);
}

/// The chat panel's text box keeps the keyboard until the page is clicked.
pub fn take_back_focus(parent: HWND) {
    let Some(panel) = panel(parent) else { return };
    unsafe {
        let focus = GetFocus();
        if focus == panel || IsChild(panel, focus).as_bool() {
            let _ = SetFocus(Some(parent));
        }
    }
}

/// The panel's window, if it's still there: Chatterino may have closed it.
fn panel(parent: HWND) -> Option<HWND> {
    let panel = HWND(PANEL.load(Ordering::Acquire) as *mut _);
    let alive = !panel.is_invalid() && unsafe { IsWindow(Some(panel)).as_bool() && GetAncestor(panel, GA_PARENT) == parent };
    alive.then_some(panel)
}

// Async: Chatterino's thread does the moving, so a busy Chatterino can't
// hold up Hydra's.
fn apply_place(panel: HWND) {
    let place = *PLACE.lock().unwrap();
    let mut applied = APPLIED.lock().unwrap();
    if *applied == Some((panel.0 as isize, place)) {
        return;
    }
    *applied = Some((panel.0 as isize, place));
    let flags = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER;
    unsafe {
        let _ = match place {
            Some(p) => SetWindowPos(panel, None, p.x, p.y, p.width, p.height, flags | SWP_SHOWWINDOW),
            None => SetWindowPos(panel, None, 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW),
        };
    }
}

/// What Chatterino's embed mode takes to change its split's channel.
fn set_channel(panel: HWND, channel: &str) -> Result<(), String> {
    let message = json!({ "type": "set-channel", "provider": "twitch", "channel-name": channel }).to_string();
    let data = COPYDATASTRUCT { dwData: 0, cbData: message.len() as u32, lpData: message.as_ptr() as *mut _ };
    let sent = unsafe {
        SendMessageTimeoutW(panel, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_ABORTIFHUNG, 2000, None)
    };
    if sent.0 == 0 {
        return Err("Chatterino didn't answer".into());
    }
    Ok(())
}

/// What the extension sends when a Twitch tab is selected: /watching
/// switches to `channel`.
fn select(exe: &std::path::Path, channel: &str) -> Result<(), String> {
    // It only checks that winId is there, unless asked to attach a window.
    send(exe, &json!({ "action": "select", "type": "twitch", "name": channel, "winId": "hydra" }))
}

/// A message to the running Chatterino, the way its browser extension sends one.
fn send(exe: &std::path::Path, message: &Value) -> Result<(), String> {
    let mut host = Command::new(exe)
        .arg(EXTENSION)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("couldn't reach Chatterino: {e}"))?;
    let sent = host.stdin.take().unwrap().write_all(&framed(&message.to_string()));
    // Done once its input ends, which dropping it above did.
    let _ = host.wait();
    sent.map_err(|e| format!("couldn't reach Chatterino: {e}"))
}

fn is_login(name: &str) -> bool {
    (1..=25).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// What the plugin calls a YouTube chat: a channel's name, or its @handle.
fn is_label(name: &str) -> bool {
    (1..=100).contains(&name.chars().count()) && !name.chars().any(char::is_control)
}

fn is_youtube_page(url: &str) -> bool {
    url.strip_prefix("https://www.youtube.com/").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_graphic()))
}

/// Before a YouTube chat: the plugin in Chatterino's Plugins folder, and on.
/// A notice if its files were just updated, which Chatterino only runs once
/// it's reloaded.
fn ensure_plugin() -> Result<Option<String>, String> {
    let chatterino = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Chatterino2")).filter(|d| d.is_dir());
    let Some(chatterino) = chatterino else {
        return Err(format!("YouTube chat takes Hydra's Chatterino plugin: {COPY_PLUGIN}"));
    };
    let changed = install_plugin(&chatterino.join("Plugins").join(PLUGIN_DIR))
        .map_err(|e| format!("Couldn't put Hydra's plugin in Chatterino's Plugins folder ({e}): {COPY_PLUGIN}"))?;
    let settings = std::fs::read_to_string(chatterino.join("Settings").join("settings.json")).unwrap_or_default();
    if !plugin_enabled(&settings) {
        return Err("Hydra's YouTube chat plugin is in Chatterino's Plugins folder. In Chatterino's Settings, under Plugins, turn on plugins and Hydra YouTube chat, then close Settings and come back to Hydra".into());
    }
    Ok(changed.then(|| "Hydra updated its Chatterino plugin: reload it in Chatterino's Settings, under Plugins".to_string()))
}

/// Writes the plugin's files into `dir` where they differ: whether any did.
/// Line endings don't count: releases up to 1.3.0-rc.1 were built with CRLF.
fn install_plugin(dir: &std::path::Path) -> std::io::Result<bool> {
    std::fs::create_dir_all(dir)?;
    let mut changed = false;
    for (name, text) in PLUGIN_FILES {
        let path = dir.join(name);
        let installed = std::fs::read_to_string(&path).ok().map(|t| t.replace('\r', ""));
        if installed.as_deref() != Some(&text.replace('\r', "")) {
            std::fs::write(&path, text)?;
            changed = true;
        }
    }
    Ok(changed)
}

/// From Chatterino's settings.json, which it saves when its Settings close:
/// plugins on, and this one. If it can't be read, Hydra doesn't nag.
fn plugin_enabled(settings: &str) -> bool {
    if settings.is_empty() {
        return false;
    }
    let Ok(s) = serde_json::from_str::<Value>(settings) else { return true };
    s["plugins"]["supportEnabled"] == true && s["plugins"]["enabledPlugins"].as_array().is_some_and(|a| a.iter().any(|p| p == PLUGIN_DIR))
}

/// What the plugin shows in YOUTUBE_SPLIT: `watch`, or nothing. Written whole
/// then renamed into place, so the plugin never reads half of it.
fn tell_plugin(watch: Option<Value>) -> Result<(), String> {
    let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA not set".to_string())?;
    let plugin = PathBuf::from(appdata).join("Chatterino2").join("Plugins").join(PLUGIN_DIR);
    if !plugin.join("init.lua").is_file() {
        return match watch {
            Some(_) => Err("YouTube chat takes Hydra's Chatterino plugin: see the README".into()),
            None => Ok(()),
        };
    }
    let data = plugin.join("data");
    std::fs::create_dir_all(&data).map_err(|e| format!("couldn't reach the Chatterino plugin: {e}"))?;
    let temp = data.join("watch.json.tmp");
    std::fs::write(&temp, watch.unwrap_or_else(|| json!({})).to_string())
        .and_then(|_| std::fs::rename(&temp, data.join("watch.json")))
        .map_err(|e| format!("couldn't reach the Chatterino plugin: {e}"))
}

/// A browser's message to a native host: its length, then the JSON.
fn framed(message: &str) -> Vec<u8> {
    let mut bytes = (message.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(message.as_bytes());
    bytes
}

/// Chatterino registers itself for its browser extension each time it
/// starts (unless it's portable), with a file that names its exe.
fn find_exe() -> Result<PathBuf, String> {
    const MISSING: &str = "Chatterino isn't installed (or is a portable copy, which Hydra can't find)";
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Google\Chrome\NativeMessagingHosts\com.chatterino.chatterino"),
            PCWSTR::null(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if found.is_err() {
        return Err(MISSING.into());
    }
    let manifest = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    let text = std::fs::read_to_string(&manifest).map_err(|_| MISSING.to_string())?;
    let exe = exe_in_manifest(&text).ok_or(MISSING)?;
    if !exe.is_file() {
        return Err(MISSING.into());
    }
    Ok(exe)
}

fn exe_in_manifest(text: &str) -> Option<PathBuf> {
    let manifest: Value = serde_json::from_str(text).ok()?;
    Some(PathBuf::from(manifest["path"].as_str()?))
}

/// Whether a process with this exe name (lowercase) is running.
fn is_running(name: &str) -> bool {
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more && !found {
            let exe = &entry.szExeFile[..entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)];
            found = String::from_utf16_lossy(exe).to_lowercase() == name;
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_what_a_browser_would() {
        assert_eq!(framed("{}"), [2, 0, 0, 0, b'{', b'}']);
        assert!(is_login("forsen_1"));
        for name in ["", "Forsen", "a b", "--help", "t:x", &"a".repeat(26)] {
            assert!(!is_login(name), "{name:?}");
        }
        let manifest = r#"{"name":"com.chatterino.chatterino","path":"C:/Program Files/Chatterino/chatterino.exe"}"#;
        assert_eq!(exe_in_manifest(manifest), Some(PathBuf::from("C:/Program Files/Chatterino/chatterino.exe")));
        assert_eq!(exe_in_manifest("{}"), None);
    }

    #[test]
    fn takes_youtube_channels() {
        for name in ["@holoen_raorapanthera", "Nimi Nightmare", "@ハンドル"] {
            assert!(is_label(name), "{name:?}");
        }
        for name in ["", "a\nb", &"a".repeat(101)] {
            assert!(!is_label(name), "{name:?}");
        }
        assert!(is_youtube_page("https://www.youtube.com/@holoen_raorapanthera/live"));
        for url in ["https://www.youtube.com/", "https://www.youtube.com/@a/live x", "http://www.youtube.com/@a/live", "https://example.com/@a"] {
            assert!(!is_youtube_page(url), "{url:?}");
        }
        assert!(is_login(YOUTUBE_SPLIT));
    }

    #[test]
    fn puts_the_plugin_in_place() {
        let dir = std::env::temp_dir().join(format!("hydra-plugin-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(install_plugin(&dir).unwrap());
        assert!(!install_plugin(&dir).unwrap(), "nothing to change");
        std::fs::write(dir.join("init.lua"), PLUGIN_FILES[1].1.replace('\n', "\r\n")).unwrap();
        assert!(!install_plugin(&dir).unwrap(), "only line endings differ");
        std::fs::write(dir.join("init.lua"), "-- older").unwrap();
        assert!(install_plugin(&dir).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("init.lua")).unwrap(), PLUGIN_FILES[1].1);
        std::fs::remove_dir_all(&dir).unwrap();

        assert!(plugin_enabled(r#"{"plugins": {"supportEnabled": true, "enabledPlugins": ["yt-chat", "hydra-youtube-chat"]}}"#));
        assert!(!plugin_enabled(r#"{"plugins": {"supportEnabled": false, "enabledPlugins": ["hydra-youtube-chat"]}}"#));
        assert!(!plugin_enabled(r#"{"plugins": {"supportEnabled": true, "enabledPlugins": ["yt-chat"]}}"#));
        assert!(!plugin_enabled(r#"{"appearance": {}}"#));
        assert!(!plugin_enabled(""));
        assert!(plugin_enabled("not json"));
    }

    #[test]
    fn only_takes_sensible_places() {
        assert!(Place { x: 0, y: 30, width: 340, height: 700 }.is_sane());
        for p in [
            Place { x: 0, y: 0, width: 0, height: 700 },
            Place { x: 0, y: 0, width: 340, height: -1 },
            Place { x: 0, y: 0, width: 100_000, height: 700 },
            Place { x: i32::MIN, y: 0, width: 340, height: 700 },
        ] {
            assert!(!p.is_sane(), "{p:?}");
        }
    }

    #[test]
    fn finds_running_programs() {
        let me = std::env::current_exe().unwrap();
        assert!(is_running(&me.file_name().unwrap().to_string_lossy().to_lowercase()));
        assert!(!is_running("no-such-program.exe"));
    }
}
