//! Command handlers dispatched by the IPC bridge (see bridge.rs/host.rs).
//! These used to be `#[tauri::command]` functions taking `State<AppState>`/
//! `AppHandle`/`tauri::ipc::Channel` — rewritten as plain functions over a
//! shared `Arc<AppState>` and `Bridge`, since nothing here is wry-hosted
//! anymore and Tauri's command macros have no transport to dispatch over.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::Value;

use crate::bridge::Bridge;
use crate::mpv::MpvInstance;
use crate::gpu_video::GpuVideoInstance;
use crate::streamlink;

#[derive(Deserialize)]
struct DebugLogArgs {
    message: String,
}

pub fn debug_log(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: DebugLogArgs = arg(&args)?;
    eprintln!("[js] {}", a.message);
    Ok(Value::Null)
}

struct Tile {
    instance: MpvInstance,
    platform: String,
    channel: String,
}

/// GPU tiles — see gpu_video.rs. Kept in a separate map from the SW-render
/// `tiles` above so the two rendering paths stay independent.
struct GpuTile {
    instance: GpuVideoInstance,
    platform: String,
    channel: String,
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

/// Was resolved via `tauri::path`'s BaseDirectory::Resource; that resolver
/// no longer exists here, so this replicates the same dev-vs-bundled
/// fallback by hand: the source resources/ folder in dev (matches
/// CARGO_MANIFEST_DIR, since `cargo run` never copies bundle resources next
/// to the exe), or an exe-relative resources/ folder for a packaged build.
fn dll_path() -> Result<PathBuf, String> {
    let dev_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/libmpv-2.dll");
    if dev_path.exists() {
        return Ok(dev_path);
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .ok_or("could not determine executable directory")?;
    let bundled = exe_dir.join("resources/libmpv-2.dll");
    if bundled.exists() {
        return Ok(bundled);
    }
    Err("could not locate libmpv-2.dll (checked dev resources/ and exe-relative resources/)".into())
}

fn layout_path() -> Result<PathBuf, String> {
    let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA not set".to_string())?;
    let dir = PathBuf::from(appdata).join("hydra");
    // Carry the saved layout over from before the app was renamed.
    let old_dir = dir.with_file_name("stream-multiview");
    if !dir.exists() && old_dir.exists() {
        let _ = std::fs::rename(&old_dir, &dir);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("layout.json"))
}

fn arg<T: for<'de> Deserialize<'de>>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|e| format!("bad arguments: {e}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedTile {
    id: String,
    platform: String,
    channel: String,
}

#[derive(Deserialize)]
struct SaveLayoutArgs {
    tiles: Vec<SavedTile>,
}

pub fn save_layout(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SaveLayoutArgs = arg(&args)?;
    let tiles = a.tiles;
    let path = layout_path()?;
    let json = serde_json::to_string(&tiles.iter().map(|t| serde_json::json!({
        "id": t.id, "platform": t.platform, "channel": t.channel,
    })).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(Value::Null)
}

pub fn load_layout(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let path = layout_path()?;
    if !path.exists() {
        return Ok(Value::Array(vec![]));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    Ok(value)
}

/// Called once per page load, before restore(): a reload (or Vite HMR full
/// reload) starts the frontend with no tiles, but every instance from the
/// previous page would otherwise keep running — SW tiles decoding unseen,
/// and GPU tiles' visuals still painting over the fresh page with no DOM
/// tile left to remove them from.
pub fn reset_streams(state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    for (_, tile) in state.tiles.lock().unwrap().drain() {
        tile.instance.quit();
    }
    for (_, tile) in state.gpu_tiles.lock().unwrap().drain() {
        tile.instance.quit();
    }
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddStreamArgs {
    tile_id: String,
    platform: String,
    channel: String,
    frames: u32,
    events: u32,
}

pub fn add_stream(state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: AddStreamArgs = arg(&args)?;
    let dll = dll_path()?;
    let instance = MpvInstance::spawn(dll, bridge.clone(), a.frames, a.events)?;

    let url = streamlink::resolve_stream_url(&a.platform, &a.channel)?;
    instance.load_url(&url)?;
    instance.set_property_string("mute", "yes");
    // New tiles always start muted (see useTiles.ts) — skip decoding audio
    // for them too, same reasoning as set_mute/set_focus below.
    instance.set_property_string("aid", "no");

    state.tiles.lock().unwrap().insert(
        a.tile_id,
        Tile {
            instance,
            platform: a.platform,
            channel: a.channel,
        },
    );
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TileIdArgs {
    tile_id: String,
}

pub fn remove_stream(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    if let Some(tile) = state.tiles.lock().unwrap().remove(&a.tile_id) {
        tile.instance.quit();
    }
    Ok(Value::Null)
}

/// Re-resolves the channel's stream URL and reloads it into the same tile
/// (used both for the manual "reload" button and frontend-driven auto-retry
/// after a stream drop / URL expiry).
pub fn reload_stream(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    // Don't hold the tiles lock across the slow streamlink subprocess call —
    // frame_consumed() needs this same lock on every rendered frame, for
    // every tile, so holding it here stalls every other tile's render loop
    // (visible as all other videos freezing) for as long as resolution takes.
    let (platform, channel) = {
        let guard = state.tiles.lock().unwrap();
        let tile = guard
            .get(&a.tile_id)
            .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
        (tile.platform.clone(), tile.channel.clone())
    };
    let url = streamlink::resolve_stream_url(&platform, &channel)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.instance.load_url(&url)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResizeTileArgs {
    tile_id: String,
    width: u32,
    height: u32,
}

pub fn resize_tile(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: ResizeTileArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.instance.set_size(a.width, a.height);
    Ok(Value::Null)
}

pub fn frame_consumed(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    if let Some(tile) = guard.get(&a.tile_id) {
        tile.instance.frame_consumed();
    }
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetMuteArgs {
    tile_id: String,
    muted: bool,
}

pub fn set_mute(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetMuteArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.instance
        .set_property_string("mute", if a.muted { "yes" } else { "no" });
    // Muting alone silences output but mpv still decodes the audio track.
    // With several concurrent tiles and only one ever actually audible,
    // that's wasted decode CPU competing with the video decode that
    // actually matters — drop the audio track entirely while muted.
    tile.instance
        .set_property_string("aid", if a.muted { "no" } else { "auto" });
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetVolumeArgs {
    tile_id: String,
    level: f64,
}

pub fn set_volume(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetVolumeArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    let pct = (a.level.clamp(0.0, 1.0) * 100.0).round() as i64;
    tile.instance.set_property_string("volume", &pct.to_string());
    Ok(Value::Null)
}

pub fn set_focus(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    for (id, tile) in guard.iter() {
        let is_focused = *id == a.tile_id;
        tile.instance
            .set_property_string("mute", if is_focused { "no" } else { "yes" });
        // See set_mute: skip decoding audio entirely for every tile that
        // isn't the one actually being listened to.
        tile.instance
            .set_property_string("aid", if is_focused { "auto" } else { "no" });
    }
    Ok(Value::Null)
}

pub fn toggle_pause(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.instance.command(&["cycle".into(), "pause".into()]);
    Ok(Value::Null)
}

// ─── GPU tiles: mpv rendered on the GPU into a DirectComposition visual in
// the same tree as the page (see gpu_video.rs), instead of the SW-render
// frame pipeline above.

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddGpuStreamArgs {
    tile_id: String,
    platform: String,
    channel: String,
    events: u32,
}

pub fn add_gpu_stream(state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: AddGpuStreamArgs = arg(&args)?;
    let dll = dll_path()?;
    let instance = GpuVideoInstance::spawn(dll, bridge.clone(), a.events)?;
    instance.set_property_string("mute", "yes");
    instance.set_property_string("aid", "no");

    // Registered before the slow streamlink resolve so the frontend's
    // set_gpu_bounds calls (fired as soon as the tile mounts) land instead
    // of failing with "no such gpu tile" until resolution finishes.
    state.gpu_tiles.lock().unwrap().insert(
        a.tile_id.clone(),
        GpuTile { instance, platform: a.platform.clone(), channel: a.channel.clone() },
    );

    let url = streamlink::resolve_stream_url(&a.platform, &a.channel)?;
    let guard = state.gpu_tiles.lock().unwrap();
    // Removed while streamlink was resolving — nothing left to load into.
    let Some(tile) = guard.get(&a.tile_id) else { return Ok(Value::Null) };
    tile.instance.load_url(&url)?;
    Ok(Value::Null)
}

pub fn remove_gpu_stream(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    if let Some(tile) = state.gpu_tiles.lock().unwrap().remove(&a.tile_id) {
        tile.instance.quit();
    }
    Ok(Value::Null)
}

/// Same shape as reload_stream: don't hold the lock across streamlink.
pub fn reload_gpu_stream(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    let (platform, channel) = {
        let guard = state.gpu_tiles.lock().unwrap();
        let tile = guard
            .get(&a.tile_id)
            .ok_or_else(|| format!("no such gpu tile: {}", a.tile_id))?;
        (tile.platform.clone(), tile.channel.clone())
    };
    let url = streamlink::resolve_stream_url(&platform, &channel)?;
    let guard = state.gpu_tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such gpu tile: {}", a.tile_id))?;
    tile.instance.load_url(&url)?;
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetGpuBoundsArgs {
    tile_id: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// x/y/width/height are physical pixels relative to the main window's
/// client area — the frontend scales the tile element's DOM rect by
/// devicePixelRatio (see syncBounds in useGpuTiles.ts).
pub fn set_gpu_bounds(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetGpuBoundsArgs = arg(&args)?;
    let guard = state.gpu_tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such gpu tile: {}", a.tile_id))?;
    tile.instance.set_bounds(a.x, a.y, a.width, a.height);
    Ok(Value::Null)
}

pub fn set_gpu_mute(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetMuteArgs = arg(&args)?;
    let guard = state.gpu_tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such gpu tile: {}", a.tile_id))?;
    tile.instance
        .set_property_string("mute", if a.muted { "yes" } else { "no" });
    tile.instance
        .set_property_string("aid", if a.muted { "no" } else { "auto" });
    Ok(Value::Null)
}
