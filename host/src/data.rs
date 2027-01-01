//! Hydra's files in %APPDATA%\\hydra, and the commands the page loads and
//! saves them with.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::AppState;
use crate::ipc::Bridge;

pub fn data_dir() -> Result<PathBuf, String> {
    let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA not set".to_string())?;
    let dir = PathBuf::from(appdata).join("hydra");
    // Carry the saved layout over from before the app was renamed.
    let old_dir = dir.with_file_name("stream-multiview");
    if !dir.exists() && old_dir.exists() {
        let _ = std::fs::rename(&old_dir, &dir);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// A file's contents, or the default if there's none. One that can't be read
/// is kept as .bad, as the next save would overwrite it.
pub fn read<T: DeserializeOwned + Default>(name: &str) -> T {
    let Ok(path) = data_dir().map(|dir| dir.join(name)) else { return T::default() };
    let Ok(raw) = std::fs::read_to_string(&path) else { return T::default() };
    serde_json::from_str(&raw).unwrap_or_else(|e| {
        crate::log!("[data] {name} unreadable ({e}); kept as .bad");
        let _ = std::fs::rename(&path, path.with_extension("json.bad"));
        T::default()
    })
}

/// Writes to another file first, which then takes the old one's place, so
/// there's always a complete one.
pub fn write<T: Serialize>(name: &str, contents: &T) -> Result<(), String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let path = data_dir()?.join(name);
    let json = serde_json::to_string_pretty(contents).map_err(|e| e.to_string())?;
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    let new = path.with_extension("json.tmp");
    std::fs::write(&new, json).map_err(|e| e.to_string())?;
    std::fs::rename(&new, path).map_err(|e| e.to_string())
}

/// The commands for a file: one returns its contents, the other replaces them
/// with the named argument.
macro_rules! data_file {
    ($load:ident, $save:ident, $file:literal, $arg:literal: $type:ty) => {
        pub fn $load(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
            serde_json::to_value(read::<$type>($file)).map_err(|e| e.to_string())
        }

        pub fn $save(_state: &AppState, _bridge: &Bridge, mut args: Value) -> Result<Value, String> {
            let contents: $type =
                serde_json::from_value(args[$arg].take()).map_err(|e| format!("bad arguments: {e}"))?;
            write($file, &contents).map(|()| Value::Null)
        }
    };
}

data_file!(load_layout, save_layout, "layout.json", "tiles": Vec<SavedTile>);
data_file!(load_favorites, save_favorites, "favorites.json", "favorites": Vec<Favorite>);
// Channels watched lately, the latest last: the add box suggests them.
data_file!(load_recent, save_recent, "recent.json", "recent": Vec<Favorite>);
// Per channel, with keys the page makes (volumeKey in links.ts): the volume
// (0-150), the quality cap (quality.rs), and whether the compressor is on.
data_file!(load_volumes, save_volumes, "volumes.json", "volumes": BTreeMap<String, u8>);
data_file!(load_qualities, save_qualities, "qualities.json", "qualities": BTreeMap<String, u32>);
data_file!(load_compressed, save_compressed, "compressor.json", "channels": BTreeSet<String>);
// Where videos were left, in seconds, the last watched one last (videoKey in
// links.ts).
data_file!(load_positions, save_positions, "positions.json", "positions": Vec<(String, f64)>);
data_file!(load_saved_settings, save_settings, "settings.json", "settings": Settings);

/// `{exists, settings}`: exists is false on first run (nothing saved yet).
pub fn load_settings(state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let exists = data_dir()?.join("settings.json").exists();
    Ok(serde_json::json!({ "exists": exists, "settings": load_saved_settings(state, bridge, args)? }))
}

#[derive(Deserialize, Serialize)]
struct SavedTile {
    id: String,
    platform: String,
    channel: String,
}

#[derive(Deserialize, Serialize)]
struct Favorite {
    platform: String,
    channel: String,
    name: Option<String>,
}

/// App-wide settings (the gear in the title bar). Missing fields take their
/// defaults, so older files and newer settings both load.
#[derive(Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    /// Volume (0-150) for channels without one of their own in volumes.json.
    default_volume: u8,
    /// Quality cap (quality.rs) for channels without one of their own.
    max_height: u32,
    /// Renderer/decoder info on tiles.
    debug_info: bool,
    /// A playing video pauses when another tile is selected (or none).
    pause_on_leave: bool,
    /// The first tile big, the others in a strip below it (S).
    spotlight: bool,
    /// The chat panel (T) and its width in pixels.
    chat_open: bool,
    /// The chat panel shows Chatterino's split (chatterino.rs), not the
    /// sites' own chat (chat.rs).
    chat_in_chatterino: bool,
    chat_width: u32,
    /// Look for a newer release once a day (see useUpdates.ts).
    check_updates: bool,
    /// A release the user chose to skip: no update dot for it.
    skipped_version: Option<String>,
    /// Last update check (ms since the epoch) and what it found, so the dot
    /// shows on startup without checking again.
    last_update_check: Option<f64>,
    latest_version: Option<String>,
    latest_url: Option<String>,
    /// An mpv hwdec value to use instead of Hydra's choice (player.rs), set
    /// by hand for trying decoders: no switch in Settings.
    decoder: Option<String>,
    /// Tiles without nvdec draw with ANGLE, where d3d11va needs no copy
    /// (gpu_video.rs). By hand, while it's new.
    angle: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            default_volume: 100,
            max_height: 1080,
            debug_info: false,
            pause_on_leave: false,
            spotlight: false,
            chat_open: false,
            chat_in_chatterino: false,
            chat_width: 340,
            check_updates: true,
            skipped_version: None,
            last_update_check: None,
            latest_version: None,
            latest_url: None,
            decoder: None,
            angle: false,
        }
    }
}

/// settings.json's decoder, if it's one mpv could take: names, commas and
/// dashes (e.g. "vulkan-copy" or "dxva2-copy,no").
pub fn decoder() -> Option<String> {
    let decoder = read::<Settings>("settings.json").decoder?;
    if is_hwdec(&decoder) {
        return Some(decoder);
    }
    crate::log!("[data] settings.json's decoder {decoder:?} isn't an mpv hwdec value; ignored");
    None
}

/// settings.json's angle.
pub fn angle() -> bool {
    read::<Settings>("settings.json").angle
}

fn is_hwdec(value: &str) -> bool {
    (1..=100).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-,".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_older_versions_get_defaults() {
        let s: Settings = serde_json::from_str(r#"{"defaultVolume": 40, "gone": 1}"#).unwrap();
        assert_eq!(s.default_volume, 40);
        assert!(s.check_updates);
        assert!(!s.debug_info);
        assert_eq!(s.max_height, 1080);
        let empty: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty.default_volume, 100);
    }

    #[test]
    fn takes_only_decoder_names() {
        for ok in ["vulkan-copy", "dxva2-copy,no", "d3d11va-copy"] {
            assert!(is_hwdec(ok), "{ok:?}");
        }
        for bad in ["", "Vulkan", "a b", "d3d11va;vo=x", &"a".repeat(101)] {
            assert!(!is_hwdec(bad), "{bad:?}");
        }
    }

    #[test]
    fn settings_round_trip_in_camel_case() {
        let json = serde_json::to_value(Settings { skipped_version: Some("1.0.0".into()), ..Settings::default() }).unwrap();
        assert_eq!(json["skippedVersion"], "1.0.0");
        assert_eq!(json["defaultVolume"], 100);
    }
}
