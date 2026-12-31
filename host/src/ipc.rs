//! How the page and the host talk (the page's side is src/bridge.ts). The
//! page posts `{kind: "invoke", id, cmd, args}` and gets a reply with that id;
//! the host can also send to a Channel the page made, by its number.
//!
//! Only the window's thread may pass messages to WebView2, so they're queued
//! for it (host.rs).

use std::sync::{mpsc, Arc};

use serde_json::json;

use crate::commands::{self, AppState};
use crate::{chat, chatterino, data, webview, window};

/// The channel for changes of the window's size, position and scale. The
/// page's own start at 1.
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

    /// Answers one invoke() call.
    pub fn reply_ok(&self, id: u32, result: serde_json::Value) {
        self.post(json!({ "kind": "reply", "id": id, "ok": true, "result": result }));
    }

    pub fn reply_err(&self, id: u32, error: String) {
        self.post(json!({ "kind": "reply", "id": id, "ok": false, "error": error }));
    }

    /// Sends to one of the page's Channels.
    pub fn send_event(&self, channel_id: u32, payload: serde_json::Value) {
        self.post(json!({ "kind": "event", "channelId": channel_id, "payload": payload }));
    }

    fn post(&self, value: serde_json::Value) {
        // Fails only while shutting down.
        if self.tx.send(value.to_string()).is_ok() {
            crate::host::wake();
        }
    }
}

/// Runs in the page before its own scripts.
pub const INIT_JS: &str = r#"
window.__hostBridge = (function () {
  let nextId = 1;
  const pending = new Map();
  const channelListeners = new Map();
  window.chrome.webview.addEventListener('message', (event) => {
    const msg = event.data;
    if (msg && msg.kind === 'reply') {
      const p = pending.get(msg.id);
      if (p) {
        pending.delete(msg.id);
        if (msg.ok) p.resolve(msg.result); else p.reject(new Error(msg.error));
      }
    } else if (msg && msg.kind === 'event') {
      const cb = channelListeners.get(msg.channelId);
      if (cb) cb(msg.payload);
    }
  });
  return {
    invoke(cmd, args) {
      return new Promise((resolve, reject) => {
        const id = nextId++;
        pending.set(id, { resolve, reject });
        window.chrome.webview.postMessage(JSON.stringify({ kind: 'invoke', id, cmd, args: args || {} }));
      });
    },
    registerChannel(channelId, cb) {
      channelListeners.set(channelId, cb);
    },
  };
})();
"#;

#[derive(serde::Deserialize)]
struct InvokeMessage {
    kind: String,
    id: u32,
    cmd: String,
    args: serde_json::Value,
}

type CommandFn = fn(&AppState, &Bridge, serde_json::Value) -> Result<serde_json::Value, String>;

fn lookup_command(cmd: &str) -> Option<CommandFn> {
    Some(match cmd {
        "log" => commands::log,
        "open_data_folder" => commands::open_data_folder,
        "save_layout" => data::save_layout,
        "load_layout" => data::load_layout,
        "reset_streams" => commands::reset_streams,
        "load_volumes" => data::load_volumes,
        "save_volumes" => data::save_volumes,
        "load_qualities" => data::load_qualities,
        "save_qualities" => data::save_qualities,
        "load_recent" => data::load_recent,
        "save_recent" => data::save_recent,
        "load_positions" => data::load_positions,
        "save_positions" => data::save_positions,
        "load_compressed" => data::load_compressed,
        "save_compressed" => data::save_compressed,
        "set_compressor" => commands::set_compressor,
        "load_settings" => data::load_settings,
        "open_url" => commands::open_url,
        "chat_memory" => chat::chat_memory,
        "still_running" => chat::still_running,
        "open_chatterino" => chatterino::open_chatterino,
        "clear_chatterino" => chatterino::clear_chatterino,
        "show_chatterino_panel" => chatterino::show_chatterino_panel,
        "place_chatterino_panel" => chatterino::place_chatterino_panel,
        "close_chatterino_panel" => chatterino::close_chatterino_panel,
        "download_update" => crate::update::download_update,
        "apply_update" => crate::update::apply_update,
        "save_settings" => data::save_settings,
        "load_favorites" => data::load_favorites,
        "save_favorites" => data::save_favorites,
        "check_live" => commands::check_live,
        "upcoming_video" => commands::upcoming_video,
        "youtube_offline" => commands::youtube_offline,
        "add_stream" => commands::add_stream,
        "remove_stream" => commands::remove_stream,
        "reload_stream" => commands::reload_stream,
        "resize_tile" => commands::resize_tile,
        "frame_consumed" => commands::frame_consumed,
        "set_mute" => commands::set_mute,
        "set_volume" => commands::set_volume,
        "set_focus" => commands::set_focus,
        "toggle_pause" => commands::toggle_pause,
        "set_paused" => commands::set_paused,
        "seek" => commands::seek,
        "set_gpu_bounds" => commands::set_gpu_bounds,
        "set_fullscreen" => window::set_fullscreen,
        "window_control" => window::window_control,
        "set_cursor_hidden" => webview::set_cursor_hidden,
        "listen_for_drags" => webview::listen_for_drags,
        _ => return None,
    })
}

/// Commands that wait on another program (streamlink, yt-dlp, the shell, Chatterino).
fn is_slow(cmd: &str) -> bool {
    matches!(
        cmd,
        "add_stream" | "reload_stream" | "check_live" | "upcoming_video" | "youtube_offline" | "open_url" | "open_data_folder"
            | "download_update" | "open_chatterino" | "clear_chatterino" | "show_chatterino_panel" | "close_chatterino_panel" | "chat_memory"
    )
}

/// Runs a command from the page off this thread, which has the window to
/// look after. Quick ones share one worker, in the order they were sent, so
/// the last of several volume changes also lands last; slow ones each get a
/// thread, so they don't hold up the rest.
pub fn dispatch(state: Arc<AppState>, bridge: Bridge, message: &str) {
    let msg = match serde_json::from_str::<InvokeMessage>(message) {
        Ok(msg) if msg.kind == "invoke" => msg,
        Ok(_) => return,
        Err(e) => {
            crate::log!("[ipc] bad message from the page: {e}");
            return;
        }
    };
    type Job = Box<dyn FnOnce() + Send>;
    static WORKER: std::sync::OnceLock<mpsc::Sender<Job>> = std::sync::OnceLock::new();

    let slow = is_slow(&msg.cmd);
    let job: Job = Box::new(move || {
        let result = match lookup_command(&msg.cmd) {
            Some(f) => f(&state, &bridge, msg.args),
            None => Err(format!("unknown command: {}", msg.cmd)),
        };
        match result {
            Ok(value) => bridge.reply_ok(msg.id, value),
            Err(e) => bridge.reply_err(msg.id, e),
        }
    });
    if slow {
        std::thread::spawn(job);
        return;
    }
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || rx.into_iter().for_each(|job| job()));
        tx
    });
    let _ = worker.send(job);
}
