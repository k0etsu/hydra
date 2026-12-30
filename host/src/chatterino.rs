//! A Twitch channel's chat in Chatterino (useChatterino.ts). Chatterino
//! takes no orders while it runs, except from its browser extension, so: if
//! it isn't running, it starts with the channel's tab; if it is, Hydra sends
//! the extension's message, which switches a /watching split to the channel.
//! Stopping sends it an empty channel name, which a Chatterino that knows to
//! empties /watching; 2.5.6 accepts it and changes nothing.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde_json::{json, Value};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

use crate::commands::{arg, AppState};
use crate::ipc::Bridge;
use crate::streamlink::CREATE_NO_WINDOW;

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

/// What the extension sends when a Twitch tab is selected: /watching
/// switches to `channel`.
fn select(exe: &std::path::Path, channel: &str) -> Result<(), String> {
    let mut host = Command::new(exe)
        .arg(EXTENSION)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("couldn't reach Chatterino: {e}"))?;
    // It only checks that winId is there, unless asked to attach a window.
    let message = json!({ "action": "select", "type": "twitch", "name": channel, "winId": "hydra" });
    let sent = host.stdin.take().unwrap().write_all(&framed(&message.to_string()));
    // Done once its input ends, which dropping it above did.
    let _ = host.wait();
    sent.map_err(|e| format!("couldn't reach Chatterino: {e}"))
}

fn is_login(name: &str) -> bool {
    (1..=25).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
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
    fn finds_running_programs() {
        let me = std::env::current_exe().unwrap();
        assert!(is_running(&me.file_name().unwrap().to_string_lossy().to_lowercase()));
        assert!(!is_running("no-such-program.exe"));
    }
}
