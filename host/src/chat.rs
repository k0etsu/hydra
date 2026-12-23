//! How much memory the page's live chat takes (useChat.ts). Twitch's and
//! YouTube's chats are known to grow for as long as they're open, so the
//! page reloads one that has grown too big, which starts it in a new process.

use std::sync::mpsc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE};

use crate::commands::{arg, AppState};
use crate::ipc::Bridge;

/// The chat pages useChat.ts embeds.
fn is_chat(url: &str) -> bool {
    url.starts_with("https://www.twitch.tv/embed/") || url.starts_with("https://www.youtube.com/live_chat")
}

/// { mb, processes }: the memory of the processes running the chat, and
/// their ids.
pub fn chat_memory(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let (tx, rx) = mpsc::channel();
    crate::host::submit_dcomp_task(move |_, _, _| {
        let sent = tx.clone();
        if let Err(e) = crate::webview::processes_with_frames(is_chat, move |pids| {
            let _ = sent.send(pids);
        }) {
            crate::log!("[chat] couldn't list WebView2's processes: {e}");
        }
    });
    let pids = rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "WebView2 didn't list its processes".to_string())?;
    let bytes: usize = pids.iter().map(|&pid| private_bytes(pid)).sum();
    Ok(json!({ "mb": bytes / (1024 * 1024), "processes": pids }))
}

#[derive(Deserialize)]
struct RunningArgs {
    pids: Vec<u32>,
}

/// Which of these processes still run: a chat's, once it's been taken away.
pub fn still_running(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: RunningArgs = arg(args)?;
    Ok(json!(a.pids.into_iter().filter(|&pid| is_running(pid)).collect::<Vec<_>>()))
}

fn is_running(pid: u32) -> bool {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return false };
        // Not signaled yet: it hasn't exited.
        let running = WaitForSingleObject(process, 0).0 == 0x102;
        let _ = CloseHandle(process);
        running
    }
}

fn private_bytes(pid: u32) -> usize {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut counters = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        let read = GetProcessMemoryInfo(process, (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(), counters.cb);
        let _ = CloseHandle(process);
        if read.is_ok() { counters.PrivateUsage } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_chats() {
        assert!(is_chat("https://www.twitch.tv/embed/northernlion/chat?parent=hydra.example&darkpopout"));
        assert!(is_chat("https://www.youtube.com/live_chat?v=abc&embed_domain=hydra.example"));
        for url in ["https://www.twitch.tv/northernlion", "https://hydra.example/index.html", "https://www.youtube.com/watch?v=abc"] {
            assert!(!is_chat(url), "{url}");
        }
    }

    #[test]
    fn measures_a_process() {
        assert!(private_bytes(std::process::id()) > 0);
        assert_eq!(private_bytes(u32::MAX), 0);
        assert!(is_running(std::process::id()));
        assert!(!is_running(u32::MAX));
    }
}
