//! Custom IPC transport for the composition-hosted main window, replacing
//! Tauri's invoke()/Channel system. That system only worked because wry
//! registered a custom `ipc://` protocol on its webview and intercepted
//! requests to it; this window's WebView2 isn't created by wry, so that
//! transport doesn't exist here (see host.rs and the option-b milestone
//! history on this branch for why the window itself changed).
//!
//! Two directions:
//! - JS -> native: `chrome.webview.postMessage(jsonString)`, decoded and
//!   dispatched by command name (see commands::dispatch).
//! - native -> JS: `PostWebMessageAsJson`, which must run on the webview's
//!   own thread (COM apartment-threading rules) — so instead of calling it
//!   directly from arbitrary worker threads (mpv decode threads, streamlink
//!   subprocess threads, per-invoke dispatch threads), every outbound
//!   message funnels through this queue, which only the host window's own
//!   message-loop thread drains.

use std::sync::mpsc;

use serde_json::json;

/// Reserved Channel id for window position/size/DPI change notifications
/// (see host.rs). JS-side `Channel` ids (bridge.ts) start at 1, so 0 never
/// collides with a real per-tile channel.
pub const WINDOW_CHANNEL_ID: u32 = 0;

#[derive(Clone)]
pub struct Bridge {
    tx: mpsc::Sender<String>,
}

impl Bridge {
    pub fn new() -> (Self, mpsc::Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        (Self { tx }, rx)
    }

    /// Queues a success reply to a specific pending `invoke()` call.
    pub fn reply_ok(&self, id: u32, result: serde_json::Value) {
        self.post(json!({ "kind": "reply", "id": id, "ok": true, "result": result }));
    }

    pub fn reply_err(&self, id: u32, error: String) {
        self.post(json!({ "kind": "reply", "id": id, "ok": false, "error": error }));
    }

    /// Pushes a one-way message to a JS-side `Channel` (see bridge.ts).
    pub fn send_event(&self, channel_id: u32, payload: serde_json::Value) {
        self.post(json!({ "kind": "event", "channelId": channel_id, "payload": payload }));
    }

    fn post(&self, value: serde_json::Value) {
        // Only fails if the host window's drain loop is gone (shutting
        // down) — nothing to do about a lost message at that point.
        if self.tx.send(value.to_string()).is_ok() {
            crate::host::wake();
        }
    }
}
