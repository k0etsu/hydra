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
use crate::mpv::{MpvEventMsg, MpvInstance};
use crate::gpu_video::GpuVideoInstance;
use crate::streamlink;

#[derive(Deserialize)]
struct LogArgs {
    message: String,
}

/// The page's errors and notable moments, for the log file.
pub fn log(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: LogArgs = arg(&args)?;
    crate::log!("[ui] {}", a.message);
    Ok(Value::Null)
}

/// GPU (gpu_video.rs) is the default renderer; SW (mpv.rs, frames over IPC
/// to a canvas) is the fallback when the GPU pipeline can't initialize —
/// e.g. a driver without WGL_NV_DX_interop2.
enum Player {
    Gpu(GpuVideoInstance),
    Sw(MpvInstance),
}

impl Player {
    fn load_url(&self, url: &str) -> Result<(), String> {
        match self {
            Player::Gpu(p) => p.load_url(url),
            Player::Sw(p) => p.load_url(url),
        }
    }

    fn set_property_string(&self, name: &str, value: &str) {
        match self {
            Player::Gpu(p) => p.set_property_string(name, value),
            Player::Sw(p) => p.set_property_string(name, value),
        }
    }

    fn try_set_property(&self, name: &str, value: &str) -> Result<(), String> {
        match self {
            Player::Gpu(p) => p.try_set_property(name, value),
            Player::Sw(p) => p.try_set_property(name, value),
        }
    }

    fn seek(&self, seconds: f64, absolute: bool) {
        let mode = if absolute { "absolute" } else { "relative" };
        match self {
            Player::Gpu(p) => p.command_string(&format!("seek {seconds} {mode}")),
            Player::Sw(p) => p.command(&["seek".into(), seconds.to_string(), mode.into()]),
        }
    }

    /// Where the next file starts, in seconds. Set before every load, as mpv
    /// keeps it.
    fn set_start(&self, seconds: f64) {
        self.set_property_string("start", &if seconds > 0.0 { seconds.to_string() } else { "none".into() });
    }

    /// Set before every load: mpv carries its pause state from one file to
    /// the next.
    fn set_paused(&self, paused: bool) {
        self.set_property_string("pause", if paused { "yes" } else { "no" });
    }

    /// Loads a stream with everything about it that mpv would otherwise carry
    /// over from the one before.
    fn load(&self, resolved: &streamlink::Resolved, how: &LoadArgs) -> Result<(), String> {
        // A YouTube link's player finds out by itself if it's live after all.
        for (name, value) in crate::mpv::buffer_options(resolved.live == Some(true)) {
            self.set_property_string(name, value);
        }
        self.set_property_string("ytdl-format", &crate::quality::ytdl_format(how.max_height));
        self.set_property_string("hls-bitrate", &resolved.bitrate.map_or("max".into(), |b| b.to_string()));
        self.set_start(how.start);
        self.set_paused(how.paused);
        self.load_url(&resolved.url)
    }

    fn cycle_pause(&self) {
        match self {
            Player::Gpu(p) => p.command_string("cycle pause"),
            Player::Sw(p) => p.command(&["cycle".into(), "pause".into()]),
        }
    }

    fn quit(&self) {
        match self {
            Player::Gpu(p) => p.quit(),
            Player::Sw(p) => p.quit(),
        }
    }
}

struct Tile {
    player: Player,
    platform: String,
    channel: String,
    /// The frontend Channel this tile's MpvEventMsg events go to.
    events: u32,
}

/// Pushes streamlink's channel name/title (Twitch) to the tile, if any.
/// resolve_stream, with errors the way the page wants them (failure.rs).
fn resolve(platform: &str, channel: &str, max_height: u32) -> Result<streamlink::Resolved, String> {
    streamlink::resolve_stream(platform, channel, max_height).map_err(|e| {
        crate::log!("[tile] {platform} {channel}: {e}");
        crate::failure::describe(&e)
    })
}

fn send_metadata(bridge: &Bridge, events: u32, resolved: &streamlink::Resolved) {
    if !resolved.qualities.is_empty() {
        let msg = MpvEventMsg::Qualities { heights: resolved.qualities.clone() };
        bridge.send_event(events, serde_json::to_value(msg).unwrap());
    }
    if resolved.author.is_some() || resolved.title.is_some() || resolved.live.is_some() {
        let msg = MpvEventMsg::Metadata {
            author: resolved.author.clone(),
            title: resolved.title.clone(),
            channel_url: None,
            live: resolved.live,
        };
        bridge.send_event(events, serde_json::to_value(msg).unwrap());
    }
}

#[derive(Default)]
pub struct AppState {
    tiles: Mutex<HashMap<String, Tile>>,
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

pub(crate) fn data_dir() -> Result<PathBuf, String> {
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

/// The host runs every IPC call on its own thread, so two saves of the same
/// file can run at once; plain fs::write let them interleave into a
/// corrupt file. Writes are serialized, and each goes to a temp file that's
/// renamed over the target, so a reader never sees a half-written file.
pub(crate) fn write_data_file(path: &PathBuf, contents: &str) -> Result<(), String> {
    static WRITE_LOCK: Mutex<()> = Mutex::new(());
    let _guard = WRITE_LOCK.lock().unwrap();
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, contents).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn layout_path() -> Result<PathBuf, String> {
    Ok(data_dir()?.join("layout.json"))
}

fn favorites_path() -> Result<PathBuf, String> {
    Ok(data_dir()?.join("favorites.json"))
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
    write_data_file(&path, &json)?;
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

#[derive(Deserialize, serde::Serialize)]
struct Favorite {
    platform: String,
    channel: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct SaveFavoritesArgs {
    favorites: Vec<Favorite>,
}

pub fn save_favorites(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SaveFavoritesArgs = arg(&args)?;
    let json = serde_json::to_string_pretty(&a.favorites).map_err(|e| e.to_string())?;
    write_data_file(&favorites_path()?, &json)?;
    Ok(Value::Null)
}

pub fn load_favorites(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let path = favorites_path()?;
    if !path.exists() {
        return Ok(Value::Array(vec![]));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    match serde_json::from_str::<Vec<Favorite>>(&raw) {
        Ok(favorites) => serde_json::to_value(favorites).map_err(|e| e.to_string()),
        Err(e) => {
            // Starting empty would let the next save overwrite whatever is
            // in there; keep it aside instead.
            crate::log!("[commands] favorites.json unreadable ({e}); kept as favorites.json.bad");
            let _ = std::fs::rename(&path, path.with_extension("json.bad"));
            Ok(Value::Array(vec![]))
        }
    }
}

/// App-wide settings (the gear in the title bar). Missing fields take their
/// defaults, so older files and newer settings both load.
#[derive(Deserialize, serde::Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    /// Volume (0-150) for channels without one of their own in volumes.json.
    default_volume: u8,
    /// Quality cap (quality.rs) for channels without one of their own.
    max_height: u32,
    /// Renderer/decoder info on tiles.
    debug_info: bool,
    /// Look for a newer release once a day (see useUpdates.ts).
    check_updates: bool,
    /// A release the user chose to skip: no update dot for it.
    skipped_version: Option<String>,
    /// Last update check (ms since the epoch) and what it found, so the dot
    /// shows on startup without checking again.
    last_update_check: Option<f64>,
    latest_version: Option<String>,
    latest_url: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            default_volume: 100,
            max_height: 1080,
            debug_info: false,
            check_updates: true,
            skipped_version: None,
            last_update_check: None,
            latest_version: None,
            latest_url: None,
        }
    }
}

#[derive(Deserialize)]
struct SaveSettingsArgs {
    settings: Settings,
}

pub fn save_settings(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let mut a: SaveSettingsArgs = arg(&args)?;
    a.settings.default_volume = a.settings.default_volume.min(150);
    let json = serde_json::to_string_pretty(&a.settings).map_err(|e| e.to_string())?;
    write_data_file(&data_dir()?.join("settings.json"), &json)?;
    Ok(Value::Null)
}

/// `{exists, settings}`: exists is false on first run (nothing saved yet).
pub fn load_settings(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let raw = std::fs::read_to_string(data_dir()?.join("settings.json")).ok();
    let settings: Settings = raw.as_deref().and_then(|r| serde_json::from_str(r).ok()).unwrap_or_default();
    Ok(serde_json::json!({ "exists": raw.is_some(), "settings": settings }))
}

#[derive(Deserialize)]
struct OpenUrlArgs {
    url: String,
}

/// What open_url accepts: Hydra's own GitHub pages (the update notice) and
/// the sites tiles play from ("Open in browser").
const OPENABLE: [&str; 9] = [
    "https://github.com/k0etsu/hydra/",
    "https://www.twitch.tv/",
    "https://twitch.tv/",
    "https://m.twitch.tv/",
    "https://clips.twitch.tv/",
    "https://www.youtube.com/",
    "https://youtube.com/",
    "https://m.youtube.com/",
    "https://youtu.be/",
];

fn openable(url: &str) -> bool {
    OPENABLE.iter().any(|site| url.starts_with(site))
}

/// Opens a page in the default browser. Only the sites above: the page
/// can't use this to launch arbitrary URLs or programs.
pub fn open_url(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: OpenUrlArgs = arg(&args)?;
    if !openable(&a.url) {
        return Err(format!("refusing to open {}", a.url));
    }
    shell_open(&a.url)
}

/// Shows Hydra's data folder, with the log file, in Explorer.
pub fn open_data_folder(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    shell_open(&data_dir()?.to_string_lossy())
}

fn shell_open(target: &str) -> Result<Value, String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let result = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
    // ShellExecute reports success as a value above 32.
    if result.0 as isize <= 32 {
        return Err(format!("couldn't open it (error {})", result.0 as isize));
    }
    Ok(Value::Null)
}

/// Per-channel volume (0-150), keyed by the frontend (see useTiles.ts).
type Volumes = std::collections::BTreeMap<String, u8>;

#[derive(Deserialize)]
struct SaveVolumesArgs {
    volumes: Volumes,
}

pub fn save_volumes(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SaveVolumesArgs = arg(&args)?;
    let json = serde_json::to_string_pretty(&a.volumes).map_err(|e| e.to_string())?;
    write_data_file(&data_dir()?.join("volumes.json"), &json)?;
    Ok(Value::Null)
}

pub fn load_volumes(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let path = data_dir()?.join("volumes.json");
    let volumes: Volumes = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    serde_json::to_value(volumes).map_err(|e| e.to_string())
}

/// Quality caps of single channels (quality.rs), same keys as Volumes.
type Qualities = std::collections::BTreeMap<String, u32>;

#[derive(Deserialize)]
struct SaveQualitiesArgs {
    qualities: Qualities,
}

pub fn save_qualities(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SaveQualitiesArgs = arg(&args)?;
    let json = serde_json::to_string_pretty(&a.qualities).map_err(|e| e.to_string())?;
    write_data_file(&data_dir()?.join("qualities.json"), &json)?;
    Ok(Value::Null)
}

pub fn load_qualities(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let qualities: Qualities = std::fs::read_to_string(data_dir()?.join("qualities.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    serde_json::to_value(qualities).map_err(|e| e.to_string())
}

/// Channels with the compressor on (see set_compressor), same keys as Volumes.
type Compressed = std::collections::BTreeSet<String>;

#[derive(Deserialize)]
struct SaveCompressedArgs {
    channels: Compressed,
}

pub fn save_compressed(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SaveCompressedArgs = arg(&args)?;
    let json = serde_json::to_string_pretty(&a.channels).map_err(|e| e.to_string())?;
    write_data_file(&data_dir()?.join("compressor.json"), &json)?;
    Ok(Value::Null)
}

pub fn load_compressed(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    let path = data_dir()?.join("compressor.json");
    let channels: Compressed = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    serde_json::to_value(channels).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
struct CheckLiveArgs {
    platform: String,
    channel: String,
}

/// For the favorites panel: resolves the channel exactly like opening it
/// would (no player involved). Offline -> `{live: false}`; any other
/// failure is returned as an error ("unknown" in the panel).
pub fn check_live(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: CheckLiveArgs = arg(&args)?;
    match streamlink::check_live(&a.platform, &a.channel) {
        Ok(r) => Ok(serde_json::json!({ "live": true, "author": r.author, "title": r.title })),
        Err(e) if e.starts_with(crate::failure::OFFLINE) => Ok(serde_json::json!({ "live": false })),
        Err(e) => Err(e),
    }
}

/// Called once per page load, before restore(): a reload (or Vite HMR full
/// reload) starts the frontend with no tiles, but every instance from the
/// previous page would otherwise keep running — SW tiles decoding unseen,
/// and GPU tiles' visuals still painting over the fresh page with no DOM
/// tile left to remove them from.
/// Asks every player to stop (app shutdown). Returns at once; their threads
/// finish on their own (mpv::LIVE_PLAYERS).
pub(crate) fn stop_all_players(state: &AppState) {
    for (_, tile) in state.tiles.lock().unwrap().drain() {
        tile.player.quit();
    }
}

pub fn reset_streams(state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    for (_, tile) in state.tiles.lock().unwrap().drain() {
        tile.player.quit();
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
    #[serde(flatten)]
    load: LoadArgs,
}

/// How to load a stream (loadArgs in useTiles.ts).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadArgs {
    /// Without starting playback.
    paused: bool,
    /// Where a video continues, in seconds.
    start: f64,
    /// The quality cap (quality.rs).
    max_height: u32,
}

/// Tries the GPU renderer first and falls back to SW if it can't start.
/// HYDRA_FORCE_SW=1 skips the GPU attempt (to exercise the fallback, or as
/// an escape hatch if the GPU path misbehaves without failing outright).
fn spawn_player(bridge: &Bridge, frames: u32, events: u32) -> Result<Player, String> {
    let dll = dll_path()?;
    if std::env::var("HYDRA_FORCE_SW").as_deref() != Ok("1") {
        match GpuVideoInstance::spawn(dll.clone(), bridge.clone(), events) {
            Ok(p) => return Ok(Player::Gpu(p)),
            Err(e) => crate::log!("[commands] GPU renderer unavailable, falling back to SW: {e}"),
        }
    }
    Ok(Player::Sw(MpvInstance::spawn(dll, bridge.clone(), frames, events)?))
}

/// Returns `{ "renderer": "gpu" | "sw" }` so the frontend knows which tile
/// component to show.
pub fn add_stream(state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: AddStreamArgs = arg(&args)?;
    let player = spawn_player(bridge, a.frames, a.events)?;
    let renderer = match player {
        Player::Gpu(_) => "gpu",
        Player::Sw(_) => "sw",
    };
    crate::log!("[tile] {} {} on {renderer}", a.platform, a.channel);
    // New tiles always start muted (see useTiles.ts).
    player.set_property_string("mute", "yes");

    // Registered before the slow streamlink resolve so set_gpu_bounds /
    // resize_tile calls fired as soon as the tile mounts land instead of
    // failing with "no such tile" until resolution finishes.
    state.tiles.lock().unwrap().insert(
        a.tile_id.clone(),
        Tile { player, platform: a.platform.clone(), channel: a.channel.clone(), events: a.events },
    );

    // Told right away, not with the reply: that only comes if the channel is
    // live, and a tile has to draw once an offline channel comes online too.
    // After registering it, as the page answers with where to draw.
    bridge.send_event(a.events, serde_json::to_value(MpvEventMsg::Renderer { renderer }).unwrap());

    let resolved = resolve(&a.platform, &a.channel, a.load.max_height)?;
    let guard = state.tiles.lock().unwrap();
    // Removed while streamlink was resolving — nothing left to load into.
    if let Some(tile) = guard.get(&a.tile_id) {
        tile.player.load(&resolved, &a.load)?;
        send_metadata(bridge, a.events, &resolved);
    }
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TileIdArgs {
    tile_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PausedArgs {
    tile_id: String,
    paused: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReloadArgs {
    tile_id: String,
    #[serde(flatten)]
    load: LoadArgs,
}

pub fn remove_stream(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    if let Some(tile) = state.tiles.lock().unwrap().remove(&a.tile_id) {
        tile.player.quit();
    }
    Ok(Value::Null)
}

/// Re-resolves the channel's stream URL and reloads it into the same tile
/// (used both for the manual "reload" button and frontend-driven auto-retry
/// after a stream drop / URL expiry).
pub fn reload_stream(state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: ReloadArgs = arg(&args)?;
    // Don't hold the tiles lock across the slow streamlink subprocess call —
    // frame_consumed() needs this same lock on every rendered SW frame, for
    // every tile, so holding it here stalls every other tile's render loop
    // (visible as all other videos freezing) for as long as resolution takes.
    let (platform, channel) = {
        let guard = state.tiles.lock().unwrap();
        let tile = guard
            .get(&a.tile_id)
            .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
        (tile.platform.clone(), tile.channel.clone())
    };
    let resolved = resolve(&platform, &channel, a.load.max_height)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.player.load(&resolved, &a.load)?;
    // Picks up a title change since the tile was added.
    send_metadata(bridge, tile.events, &resolved);
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResizeTileArgs {
    tile_id: String,
    width: u32,
    height: u32,
}

/// SW tiles only — GPU tiles are sized through set_gpu_bounds.
pub fn resize_tile(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: ResizeTileArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    if let Player::Sw(p) = &tile.player {
        p.set_size(a.width, a.height);
    }
    Ok(Value::Null)
}

pub fn frame_consumed(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    if let Some(Tile { player: Player::Sw(p), .. }) = guard.get(&a.tile_id) {
        p.frame_consumed();
    }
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
/// devicePixelRatio (see syncBounds in useTiles.ts).
pub fn set_gpu_bounds(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetGpuBoundsArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    match guard.get(&a.tile_id) {
        Some(Tile { player: Player::Gpu(p), .. }) => {
            p.set_bounds(a.x, a.y, a.width, a.height);
            Ok(Value::Null)
        }
        Some(_) => Err(format!("not a gpu tile: {}", a.tile_id)),
        None => Err(format!("no such tile: {}", a.tile_id)),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetMuteArgs {
    tile_id: String,
    muted: bool,
}

// Mute only — never disable the audio track (aid=no) to save decode CPU.
// Re-enabling a track makes mpv resume it from the demuxer's read position,
// which runs up to the whole cache ahead of playback, so audio stayed
// silent for that long after unmuting/focusing.
pub fn set_mute(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetMuteArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.player
        .set_property_string("mute", if a.muted { "yes" } else { "no" });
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
    // Up to 150% (volume-max in both players' options).
    let pct = (a.level.clamp(0.0, 1.5) * 100.0).round() as i64;
    tile.player.try_set_property("volume", &pct.to_string())?;
    Ok(Value::Null)
}

/// Raises quiet parts and tames peaks: for streams whose mix is too quiet
/// overall. A plain compressor, no lookahead, so it adds no audio delay.
const COMPRESSOR_FILTER: &str =
    "lavfi-acompressor=threshold=0.1:ratio=4:attack=10:release=200:makeup=3";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetCompressorArgs {
    tile_id: String,
    on: bool,
}

pub fn set_compressor(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetCompressorArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.player.try_set_property("af", if a.on { COMPRESSOR_FILTER } else { "" })?;
    Ok(Value::Null)
}

pub fn set_focus(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    for (id, tile) in guard.iter() {
        let is_focused = *id == a.tile_id;
        tile.player
            .set_property_string("mute", if is_focused { "no" } else { "yes" });
    }
    Ok(Value::Null)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeekArgs {
    tile_id: String,
    seconds: f64,
    #[serde(default)]
    absolute: bool,
}

/// Skips a video (VOD) forward or back by `seconds`, or jumps to that
/// position with `absolute`.
pub fn seek(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SeekArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.player.seek(a.seconds, a.absolute);
    Ok(Value::Null)
}

pub fn set_paused(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: PausedArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.player.set_paused(a.paused);
    Ok(Value::Null)
}

pub fn toggle_pause(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(&args)?;
    let guard = state.tiles.lock().unwrap();
    let tile = guard
        .get(&a.tile_id)
        .ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.player.cycle_pause();
    Ok(Value::Null)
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
    fn settings_round_trip_in_camel_case() {
        let json = serde_json::to_value(Settings { skipped_version: Some("1.0.0".into()), ..Settings::default() }).unwrap();
        assert_eq!(json["skippedVersion"], "1.0.0");
        assert_eq!(json["defaultVolume"], 100);
    }

    #[test]
    fn only_known_sites_open_in_the_browser() {
        for url in [
            "https://github.com/k0etsu/hydra/releases",
            "https://www.twitch.tv/ludwig",
            "https://youtu.be/abc",
        ] {
            assert!(openable(url), "{url}");
        }
        for url in [
            "https://example.com/",
            "http://www.twitch.tv/x",
            "https://www.twitch.tv.example.com/",
            "https://github.com/other/repo",
            "file:///C:/Windows/System32/calc.exe",
            "calc.exe",
        ] {
            assert!(!openable(url), "{url}");
        }
    }
}
