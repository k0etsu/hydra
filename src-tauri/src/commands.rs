use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::mpv::{MpvEventMsg, MpvInstance};
use crate::mpv_gpu::MpvGpuInstance;
use crate::streamlink;

/// Diagnostic passthrough: prints to the terminal running `tauri dev`.
/// Devtools has repeatedly been unreliable to drive via UI automation in
/// this session — this is a much more robust channel for frontend debug
/// output while that's the case.
#[tauri::command]
pub fn debug_log(message: String) {
    eprintln!("[js] {message}");
}

struct Tile {
    instance: MpvInstance,
    platform: String,
    channel: String,
}

/// Option A tiles — see mpv_gpu.rs/overlay.rs. Kept in a separate map from
/// the SW-render `tiles` above so the two rendering paths stay independent.
struct GpuTile {
    instance: MpvGpuInstance,
}

#[derive(Default)]
pub struct AppState {
    tiles: Mutex<HashMap<String, Tile>>,
    gpu_tiles: Mutex<HashMap<String, GpuTile>>,
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }
}

fn dll_path(app: &AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        // `tauri dev` runs `cargo run` directly and never copies bundle
        // resources next to the exe (that only happens on `tauri build`),
        // so BaseDirectory::Resource points at a nonexistent file in dev.
        // Read straight from the source resources/ folder instead.
        let dev_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/libmpv-2.dll");
        if dev_path.exists() {
            return Ok(dev_path);
        }
    }
    app.path()
        .resolve("libmpv-2.dll", tauri::path::BaseDirectory::Resource)
        .map_err(|e| format!("could not locate libmpv-2.dll resource: {e}"))
}

#[tauri::command]
pub async fn add_stream(
    app: AppHandle,
    state: State<'_, AppState>,
    tile_id: String,
    platform: String,
    channel: String,
    frames: Channel<tauri::ipc::Response>,
    events: Channel<MpvEventMsg>,
) -> Result<(), String> {
    let dll = dll_path(&app)?;
    let instance = MpvInstance::spawn(dll, frames, events)?;

    let url = streamlink::resolve_stream_url(&platform, &channel)?;
    instance.load_url(&url)?;
    instance.set_property_string("mute", "yes");
    // New tiles always start muted (see useTiles.ts) — skip decoding audio
    // for them too, same reasoning as set_mute/set_focus below.
    instance.set_property_string("aid", "no");

    state.tiles.lock().unwrap().insert(
        tile_id,
        Tile {
            instance,
            platform,
            channel,
        },
    );
    Ok(())
}

#[tauri::command]
pub fn remove_stream(state: State<'_, AppState>, tile_id: String) -> Result<(), String> {
    if let Some(tile) = state.tiles.lock().unwrap().remove(&tile_id) {
        tile.instance.quit();
    }
    Ok(())
}

/// Re-resolves the channel's stream URL and reloads it into the same tile
/// (used both for the manual "reload" button and frontend-driven auto-retry
/// after a stream drop / URL expiry).
#[tauri::command]
pub fn reload_stream(state: State<'_, AppState>, tile_id: String) -> Result<(), String> {
    // Don't hold the tiles lock across the slow streamlink subprocess call —
    // frame_consumed() needs this same lock on every rendered frame, for
    // every tile, so holding it here stalls every other tile's render loop
    // (visible as all other videos freezing) for as long as resolution takes.
    let (platform, channel) = {
        let guard = state.tiles.lock().unwrap();
        let tile = guard
            .get(&tile_id)
            .ok_or_else(|| format!("no such tile: {tile_id}"))?;
        (tile.platform.clone(), tile.channel.clone())
    };
    let url = streamlink::resolve_stream_url(&platform, &channel)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&tile_id)
        .ok_or_else(|| format!("no such tile: {tile_id}"))?;
    tile.instance.load_url(&url)
}

#[tauri::command]
pub fn resize_tile(state: State<'_, AppState>, tile_id: String, width: u32, height: u32) -> Result<(), String> {
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&tile_id)
        .ok_or_else(|| format!("no such tile: {tile_id}"))?;
    tile.instance.set_size(width, height);
    Ok(())
}

#[tauri::command]
pub fn frame_consumed(state: State<'_, AppState>, tile_id: String) -> Result<(), String> {
    let guard = state.tiles.lock().unwrap();
    if let Some(tile) = guard.get(&tile_id) {
        tile.instance.frame_consumed();
    }
    Ok(())
}

#[tauri::command]
pub fn set_mute(state: State<'_, AppState>, tile_id: String, muted: bool) -> Result<(), String> {
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&tile_id)
        .ok_or_else(|| format!("no such tile: {tile_id}"))?;
    tile.instance
        .set_property_string("mute", if muted { "yes" } else { "no" });
    // Muting alone silences output but mpv still decodes the audio track.
    // With several concurrent tiles and only one ever actually audible,
    // that's wasted decode CPU competing with the video decode that
    // actually matters — drop the audio track entirely while muted.
    tile.instance
        .set_property_string("aid", if muted { "no" } else { "auto" });
    Ok(())
}

#[tauri::command]
pub fn set_volume(state: State<'_, AppState>, tile_id: String, level: f64) -> Result<(), String> {
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&tile_id)
        .ok_or_else(|| format!("no such tile: {tile_id}"))?;
    let pct = (level.clamp(0.0, 1.0) * 100.0).round() as i64;
    tile.instance.set_property_string("volume", &pct.to_string());
    Ok(())
}

#[tauri::command]
pub fn set_focus(state: State<'_, AppState>, tile_id: String) -> Result<(), String> {
    let guard = state.tiles.lock().unwrap();
    for (id, tile) in guard.iter() {
        let is_focused = *id == tile_id;
        tile.instance
            .set_property_string("mute", if is_focused { "no" } else { "yes" });
        // See set_mute: skip decoding audio entirely for every tile that
        // isn't the one actually being listened to.
        tile.instance
            .set_property_string("aid", if is_focused { "auto" } else { "no" });
    }
    Ok(())
}

#[tauri::command]
pub fn toggle_pause(state: State<'_, AppState>, tile_id: String) -> Result<(), String> {
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&tile_id)
        .ok_or_else(|| format!("no such tile: {tile_id}"))?;
    tile.instance.command(&["cycle".into(), "pause".into()]);
    Ok(())
}

// ─── Option A: GPU-rendered overlay-window tiles ────────────────────────────

#[tauri::command]
pub async fn add_gpu_stream(
    app: AppHandle,
    state: State<'_, AppState>,
    tile_id: String,
    platform: String,
    channel: String,
    events: Channel<MpvEventMsg>,
) -> Result<(), String> {
    let dll = dll_path(&app)?;
    let instance = MpvGpuInstance::spawn(dll, events)?;

    let url = streamlink::resolve_stream_url(&platform, &channel)?;
    instance.load_url(&url)?;
    instance.set_property_string("mute", "yes");

    state
        .gpu_tiles
        .lock()
        .unwrap()
        .insert(tile_id, GpuTile { instance });
    Ok(())
}

#[tauri::command]
pub fn remove_gpu_stream(state: State<'_, AppState>, tile_id: String) -> Result<(), String> {
    if let Some(tile) = state.gpu_tiles.lock().unwrap().remove(&tile_id) {
        tile.instance.quit();
    }
    Ok(())
}

/// x/y/width/height are absolute screen coordinates in physical pixels —
/// the frontend computes these from the tile element's DOM rect plus the
/// main window's screen position (see resizeGpuTile in useTiles.ts).
#[tauri::command]
pub fn set_gpu_bounds(
    state: State<'_, AppState>,
    tile_id: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    let guard = state.gpu_tiles.lock().unwrap();
    let tile = guard
        .get(&tile_id)
        .ok_or_else(|| format!("no such gpu tile: {tile_id}"))?;
    tile.instance.set_bounds(x, y, width, height);
    Ok(())
}

#[tauri::command]
pub fn set_gpu_mute(state: State<'_, AppState>, tile_id: String, muted: bool) -> Result<(), String> {
    let guard = state.gpu_tiles.lock().unwrap();
    let tile = guard
        .get(&tile_id)
        .ok_or_else(|| format!("no such gpu tile: {tile_id}"))?;
    tile.instance
        .set_property_string("mute", if muted { "yes" } else { "no" });
    Ok(())
}
