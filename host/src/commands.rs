//! What the page can ask for (ipc.rs has the list), except for its files
//! (data.rs) and the window (window.rs).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::Value;

use crate::ipc::Bridge;
use crate::player::{LoadArgs, Player, PlayerEvent, Video};
use crate::relay::Relay;
use crate::streamlink;

#[derive(Deserialize)]
struct LogArgs {
    message: String,
}

/// The page's errors and notable moments, for the log file.
pub fn log(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: LogArgs = arg(args)?;
    crate::log!("[ui] {}", a.message);
    Ok(Value::Null)
}

struct Tile {
    player: Player,
    platform: String,
    channel: String,
    /// The frontend Channel this tile's PlayerEvents go to.
    events: u32,
    /// What serves the stream, if anything (relay.rs).
    relay: Option<Relay>,
}

impl Tile {
    /// Plays what was found. The relay serving the stream before goes a
    /// moment later: right away, mpv could read the end of the old stream
    /// before switching, and take it for the stream having ended.
    fn load(&mut self, bridge: &Bridge, mut resolved: streamlink::Resolved, how: &LoadArgs) -> Result<(), String> {
        self.player.load(&resolved, how)?;
        if let Some(old) = std::mem::replace(&mut self.relay, resolved.relay.take()) {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(2));
                drop(old);
            });
        }
        // Picks up a title change since the tile was added.
        send_metadata(bridge, self.events, resolved);
        Ok(())
    }
}

/// resolve_stream, with errors the way the page wants them (failure.rs).
fn resolve(bridge: &Bridge, events: u32, platform: &str, channel: &str, max_height: u32) -> Result<streamlink::Resolved, String> {
    let bridge = bridge.clone();
    let on_ad_break = Box::new(move |seconds| PlayerEvent::AdBreak { seconds }.send(&bridge, events));
    streamlink::resolve_stream(platform, channel, max_height, Some(on_ad_break)).map_err(|e| {
        crate::log!("[tile] {platform} {channel}: {e}");
        crate::failure::describe(&e)
    })
}

/// What the lookup found out about the stream, for its tile.
fn send_metadata(bridge: &Bridge, events: u32, resolved: streamlink::Resolved) {
    let streamlink::Resolved { author, title, live, started, qualities, .. } = resolved;
    if !qualities.is_empty() {
        PlayerEvent::Qualities { heights: qualities }.send(bridge, events);
    }
    if author.is_some() || title.is_some() || live.is_some() {
        PlayerEvent::Metadata { author, title, channel_url: None, live, started }.send(bridge, events);
    }
}

#[derive(Default)]
pub struct AppState {
    tiles: Mutex<HashMap<String, Tile>>,
}

impl AppState {
    fn with_tile<R>(&self, id: &str, f: impl FnOnce(&Tile) -> Result<R, String>) -> Result<R, String> {
        let tiles = self.tiles.lock().unwrap();
        f(tiles.get(id).ok_or_else(|| format!("no such tile: {id}"))?)
    }

    /// For commands that only do something to a tile's player.
    fn player(&self, id: &str, f: impl FnOnce(&Player) -> Result<(), String>) -> Result<Value, String> {
        self.with_tile(id, |tile| f(&tile.player)).map(|()| Value::Null)
    }
}

/// libmpv-2.dll: from the source folder in development, next to hydra.exe in
/// a release.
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

pub fn arg<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| format!("bad arguments: {e}"))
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
    let a: OpenUrlArgs = arg(args)?;
    if !openable(&a.url) {
        return Err(format!("refusing to open {}", a.url));
    }
    shell_open(&a.url)
}

/// Shows Hydra's data folder, with the log file, in Explorer.
pub fn open_data_folder(_state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    shell_open(&crate::data::data_dir()?.to_string_lossy())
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

#[derive(Deserialize)]
struct CheckLiveArgs {
    platform: String,
    channel: String,
}

/// For the favorites panel: resolves the channel exactly like opening it
/// would (no player involved). Offline -> `{live: false}`; any other
/// failure is returned as an error ("unknown" in the panel).
pub fn check_live(_state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: CheckLiveArgs = arg(args)?;
    match streamlink::check_live(&a.platform, &a.channel) {
        Ok(r) => Ok(serde_json::json!({ "live": true, "author": r.author, "title": r.title })),
        Err(e) if e.starts_with(crate::failure::OFFLINE) => Ok(serde_json::json!({ "live": false })),
        Err(e) => Err(e),
    }
}

/// Asks every player to stop. Returns at once; their threads finish on their
/// own (player::LIVE_PLAYERS).
pub(crate) fn stop_all_players(state: &AppState) {
    state.tiles.lock().unwrap().clear();
}

/// The page starts out without tiles, also when it's reloaded, so what the
/// previous one had open has to go.
pub fn reset_streams(state: &AppState, _bridge: &Bridge, _args: Value) -> Result<Value, String> {
    stop_all_players(state);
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

/// Starts a player for a new tile and loads its stream.
pub fn add_stream(state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: AddStreamArgs = arg(args)?;
    let player = Player::start(&dll_path()?, bridge, a.frames, a.events)?;
    let renderer = player.renderer();
    crate::log!("[tile] {} {} on {renderer}", a.platform, a.channel);
    // New tiles always start muted (see useTiles.ts).
    player.set_muted(true)?;

    // Registered before the slow streamlink resolve so set_gpu_bounds /
    // resize_tile calls fired as soon as the tile mounts land instead of
    // failing with "no such tile" until resolution finishes.
    state.tiles.lock().unwrap().insert(
        a.tile_id.clone(),
        Tile { player, platform: a.platform.clone(), channel: a.channel.clone(), events: a.events, relay: None },
    );

    // Told right away, not with the reply: that only comes if the channel is
    // live, and a tile has to draw once an offline channel comes online too.
    // After registering it, as the page answers with where to draw.
    PlayerEvent::Renderer { renderer }.send(bridge, a.events);

    let resolved = resolve(bridge, a.events, &a.platform, &a.channel, a.load.max_height)?;
    // Removed while streamlink was resolving — nothing left to load into.
    if let Some(tile) = state.tiles.lock().unwrap().get_mut(&a.tile_id) {
        tile.load(bridge, resolved, &a.load)?;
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
    let a: TileIdArgs = arg(args)?;
    state.tiles.lock().unwrap().remove(&a.tile_id);
    Ok(Value::Null)
}

/// Re-resolves the channel's stream URL and reloads it into the same tile
/// (used both for the manual "reload" button and frontend-driven auto-retry
/// after a stream drop / URL expiry).
pub fn reload_stream(state: &AppState, bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: ReloadArgs = arg(args)?;
    // Don't hold the tiles lock across the slow streamlink subprocess call —
    // frame_consumed() needs this same lock on every rendered SW frame, for
    // every tile, so holding it here stalls every other tile's render loop
    // (visible as all other videos freezing) for as long as resolution takes.
    let (platform, channel, events) =
        state.with_tile(&a.tile_id, |tile| Ok((tile.platform.clone(), tile.channel.clone(), tile.events)))?;
    let resolved = resolve(bridge, events, &platform, &channel, a.load.max_height)?;
    let mut tiles = state.tiles.lock().unwrap();
    let tile = tiles.get_mut(&a.tile_id).ok_or_else(|| format!("no such tile: {}", a.tile_id))?;
    tile.load(bridge, resolved, &a.load).map(|()| Value::Null)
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
    let a: ResizeTileArgs = arg(args)?;
    state.player(&a.tile_id, |player| {
        if let Video::Sw(video) = &player.video {
            video.set_size(a.width, a.height);
        }
        Ok(())
    })
}

pub fn frame_consumed(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(args)?;
    state.player(&a.tile_id, |player| {
        if let Video::Sw(video) = &player.video {
            video.frame_consumed();
        }
        Ok(())
    })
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
    let a: SetGpuBoundsArgs = arg(args)?;
    state.player(&a.tile_id, |player| match &player.video {
        Video::Gpu(video) => {
            video.set_bounds(a.x, a.y, a.width, a.height);
            Ok(())
        }
        Video::Sw(_) => Err(format!("not a gpu tile: {}", a.tile_id)),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetMuteArgs {
    tile_id: String,
    muted: bool,
}

pub fn set_mute(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetMuteArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.set_muted(a.muted))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetSubtitlesArgs {
    tile_id: String,
    /// None: no subtitles.
    track: Option<i64>,
}

pub fn set_subtitles(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetSubtitlesArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.set_subtitles(a.track))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubtitleStyleArgs {
    tile_id: String,
    style: crate::player::SubtitleStyle,
}

pub fn set_subtitle_style(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SubtitleStyleArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.set_subtitle_style(&a.style))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetVolumeArgs {
    tile_id: String,
    level: f64,
}

pub fn set_volume(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetVolumeArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.set_volume(a.level))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetCompressorArgs {
    tile_id: String,
    on: bool,
}

pub fn set_compressor(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: SetCompressorArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.set_compressor(a.on))
}

pub fn set_focus(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(args)?;
    let guard = state.tiles.lock().unwrap();
    for (id, tile) in guard.iter() {
        let is_focused = *id == a.tile_id;
        // One that has stopped is no reason to skip the others.
        let _ = tile.player.set_muted(!is_focused);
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
    let a: SeekArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.seek(a.seconds, a.absolute))
}

pub fn set_paused(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: PausedArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.set_paused(a.paused))
}

pub fn toggle_pause(state: &AppState, _bridge: &Bridge, args: Value) -> Result<Value, String> {
    let a: TileIdArgs = arg(args)?;
    state.player(&a.tile_id, |player| player.toggle_pause())
}

#[cfg(test)]
mod tests {
    use super::*;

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
