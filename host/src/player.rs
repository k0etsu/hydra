//! A tile's player: an mpv on a thread of its own, drawn by one of two
//! renderers (gpu_video.rs, or sw_video.rs if that one can't start). This is
//! everything they share: mpv's settings, its events, and the controls.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Weak};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::ipc::Bridge;
use crate::gpu_video::GpuVideo;
use crate::mpv::{Event, Format, Mpv, Value};
use crate::streamlink::Resolved;
use crate::sw_video::SwVideo;

/// What a tile's player tells the page (PlayerEvent in types.ts).
#[derive(serde::Serialize)]
#[serde(tag = "event", content = "data")]
pub enum PlayerEvent {
    /// Which renderer the tile got ("gpu" or "sw"), as soon as it's known.
    Renderer { renderer: &'static str },
    FileLoaded,
    /// Loading failed or the stream broke off. error: see failure.rs.
    FileEnded { error: String },
    TimeUpdate { seconds: f64 },
    /// 0: no duration, or not known at the moment.
    DurationChange { seconds: f64 },
    PauseChange { paused: bool },
    /// The decoder mpv is using: a hwdec name like "nvdec" or
    /// "d3d11va-copy", or "no" for software decoding.
    Decoder { hwdec: String },
    /// The height of the picture being played, in lines.
    Height { lines: u32 },
    /// Played to the end. mpv then holds the last frame (keep-open), so
    /// there's no end-of-file event.
    Ended,
    /// The heights the stream comes in, best first.
    Qualities { heights: Vec<u32> },
    /// The subtitle tracks there are, and the one showing.
    Subtitles { tracks: Vec<SubtitleTrack>, selected: Option<i64> },
    /// Twitch started an ad break, which the stream skips by stopping until
    /// it's over: its length in seconds, 0 if not known (relay.rs).
    AdBreak { seconds: u32 },
    /// A live stream: how many seconds of it mpv has that haven't played
    /// yet, and the speed it's playing at to stay close to live (CatchUp).
    Buffer { seconds: f64, speed: f64 },
    /// Channel name and stream title, from streamlink or yt-dlp.
    /// channel_url: YouTube only, so a tile opened from a video link can be
    /// favorited as its channel.
    /// live: whether it's a live stream rather than a video (VOD), when
    /// known. mpv can't tell: it reports live HLS as seekable, with the
    /// playlist window as its duration.
    /// started: when a live stream began, in seconds since 1970, if known.
    Metadata { author: Option<String>, title: Option<String>, channel_url: Option<String>, live: Option<bool>, started: Option<f64> },
}

impl PlayerEvent {
    pub fn send(self, bridge: &Bridge, channel: u32) {
        bridge.send_event(channel, serde_json::to_value(self).unwrap());
    }
}

/// How to load a stream (from the page, useTiles.ts).
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadArgs {
    /// Without starting playback.
    paused: bool,
    /// Where a video continues, in seconds.
    start: f64,
    /// The quality cap (quality.rs).
    pub max_height: u32,
}

/// A subtitle track, as the page lists it (a tile's menu).
#[derive(serde::Serialize, Clone, PartialEq, Debug)]
pub struct SubtitleTrack {
    id: i64,
    title: Option<String>,
    lang: Option<String>,
    /// Closed captions carried in the picture (sub-create-cc-track). There's
    /// such a track for every video, whether it has any or not.
    captions: bool,
}

/// How subtitles look (Settings › Subtitles, subtitles.ts), kept in
/// settings.json.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SubtitleStyle {
    /// 1 is mpv's own size, which follows the tile's.
    scale: f64,
    /// "#rrggbb".
    color: String,
    /// "outline", "box" or "none".
    background: String,
    /// The box's, 0 to 1.
    box_opacity: f64,
    /// How far up from the bottom, in percent of the picture's height.
    position: f64,
}

/// mpv's look, a little higher up, clear of the tile's hover bar.
impl Default for SubtitleStyle {
    fn default() -> Self {
        SubtitleStyle { scale: 1.0, color: "#ffffff".into(), background: "outline".into(), box_opacity: 0.6, position: 8.0 }
    }
}

/// mpv's options for a style. Values out of range are brought in, and a
/// color that isn't "#rrggbb" stays white.
fn style_options(style: &SubtitleStyle) -> Vec<(&'static str, String)> {
    let hex = style.color.strip_prefix('#').filter(|c| c.len() == 6 && c.chars().all(|c| c.is_ascii_hexdigit()));
    let alpha = (style.box_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (border, outline) = match style.background.as_str() {
        "box" => ("background-box", "3"),
        "none" => ("outline-and-shadow", "0"),
        _ => ("outline-and-shadow", "3"),
    };
    vec![
        ("sub-scale", style.scale.clamp(0.5, 2.0).to_string()),
        ("sub-color", format!("#{}", hex.unwrap_or("ffffff"))),
        ("sub-border-style", border.to_string()),
        ("sub-outline-size", outline.to_string()),
        ("sub-back-color", format!("#{alpha:02x}000000")),
        ("sub-pos", (100.0 - style.position.clamp(0.0, 50.0)).round().to_string()),
    ]
}

const OPTIONS: &[(&str, &str)] = &[
    ("vo", "libmpv"),
    ("config", "no"),
    ("terminal", "no"),
    ("idle", "yes"),
    // At the end, hold the last frame, without pausing: the pause would carry
    // over to the next load (a reload, or a channel coming back live).
    ("keep-open", "yes"),
    ("keep-open-pause", "no"),
    // The page has all the controls. Media keys and the Windows media overlay
    // must never control Hydra.
    ("osc", "no"),
    ("osd-level", "0"),
    ("input-default-bindings", "no"),
    ("input-vo-keyboard", "no"),
    ("input-media-keys", "no"),
    ("media-controls", "no"),
    // The volume slider goes to 150% (mpv's default limit is 130).
    ("volume-max", "150"),
    // YouTube live streams only offer separate audio and video tracks. By
    // default the ytdl hook opens them as two streams with a start offset
    // each, which left the video up to a second behind the audio. The master
    // manifest has both on one timeline.
    ("script-opts", "ytdl_hook-use_manifests=yes"),
    // For streams the GPU can't decode: mpv would take a thread per CPU core
    // for every tile.
    ("vd-lavc-threads", "2"),
    // Subtitles only when they're chosen (a tile's menu), and closed captions
    // (Twitch's) as a track to choose.
    ("sid", "no"),
    ("sub-create-cc-track", "yes"),
    ("framedrop", "vo"),
    // Sizes: buffer_options. If the buffer runs dry for a moment, play
    // whatever comes instead of stopping to fill it.
    ("cache", "yes"),
    ("cache-pause", "no"),
    // Some servers stall mid-stream without an error, and mpv would wait
    // forever. This makes it one, so the page reconnects.
    ("network-timeout", "10"),
];

/// From -20 dB up, 4:1, then +9.5 dB, for streams whose mix is too quiet. No
/// lookahead, so no audio delay.
const COMPRESSOR_FILTER: &str = "lavfi-acompressor=threshold=0.1:ratio=4:attack=10:release=200:makeup=3";

/// How much a player keeps in memory: ahead of what's playing, and behind it
/// for skipping back. A live stream only ever has a few seconds ahead, and
/// can't be skipped. 64 MiB is about a minute of 1080p60.
fn buffer_options(live: bool) -> [(&'static str, &'static str); 2] {
    let (ahead, behind) = if live { ("32MiB", "0") } else { ("64MiB", "32MiB") };
    [("demuxer-max-bytes", ahead), ("demuxer-max-back-bytes", behind)]
}

/// mpv's hwdec setting: `HYDRA_HWDEC` if set (to try a specific decoder),
/// else `default`.
pub fn hwdec_option(default: &str) -> String {
    std::env::var("HYDRA_HWDEC").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

// ─── Controls ───────────────────────────────────────────────────────────────

pub enum Video {
    Gpu(GpuVideo),
    Sw(SwVideo),
}

/// Dropping it stops the player.
pub struct Player {
    /// Owned by the player's thread, so it goes away there, along with the
    /// renderer using it.
    mpv: Weak<Mpv>,
    running: Arc<AtomicBool>,
    pub video: Video,
}

impl Player {
    /// Tries the GPU renderer first. HYDRA_FORCE_SW=1 skips it. frames,
    /// events: the page's channels for software-rendered frames and for
    /// PlayerEvents.
    pub fn start(dll: &Path, bridge: &Bridge, frames: u32, events: u32) -> Result<Self, String> {
        if std::env::var("HYDRA_FORCE_SW").as_deref() != Ok("1") {
            match GpuVideo::start(dll, bridge, events) {
                Ok(player) => return Ok(player),
                Err(e) => crate::log!("[player] GPU renderer unavailable, using the software one: {e}"),
            }
        }
        SwVideo::start(dll, bridge, frames, events)
    }

    /// The renderer's name for the page.
    pub fn renderer(&self) -> &'static str {
        match self.video {
            Video::Gpu(_) => "gpu",
            Video::Sw(_) => "sw",
        }
    }

    fn mpv(&self) -> Result<Arc<Mpv>, String> {
        self.mpv.upgrade().ok_or_else(|| "player has shut down".into())
    }

    /// Loads a stream, setting everything about it that mpv would otherwise
    /// carry over from the one before.
    pub fn load(&self, resolved: &Resolved, how: &LoadArgs) -> Result<(), String> {
        let mpv = self.mpv()?;
        // A YouTube link's player finds out by itself if it's live after all.
        for (name, value) in buffer_options(resolved.live == Some(true)) {
            mpv.set(name, value)?;
        }
        mpv.set("ytdl-format", &crate::quality::ytdl_format(how.max_height))?;
        mpv.set("hls-bitrate", &resolved.bitrate.map_or("max".into(), |b| b.to_string()))?;
        mpv.set(LIVE, yes_no(resolved.live == Some(true)))?;
        mpv.set("speed", "1")?;
        self.set_paused(how.paused)?;
        // Options of the file. The start time beats the time in a YouTube
        // link, which the ytdl hook would start at. A relayed stream stops
        // during ads, and the relay ends it if Twitch stops sending.
        let mut options = Vec::new();
        if how.start > 0.0 {
            options.push(format!("start={}", how.start));
        }
        if resolved.relay.is_some() {
            options.push("network-timeout=0".to_string());
        }
        let options = if options.is_empty() { String::new() } else { format!(" replace -1 {}", options.join(",")) };
        mpv.command(&format!("loadfile \"{}\"{options}", resolved.url.replace('"', "\\\"")));
        Ok(())
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.mpv()?.set("pause", yes_no(paused))
    }

    pub fn toggle_pause(&self) -> Result<(), String> {
        self.mpv()?.command("cycle pause");
        Ok(())
    }

    /// By this many seconds, or to that position with `absolute`.
    pub fn seek(&self, seconds: f64, absolute: bool) -> Result<(), String> {
        self.mpv()?.command(&format!("seek {seconds} {}", if absolute { "absolute" } else { "relative" }));
        Ok(())
    }

    /// Mute only, never turn the audio track off to save CPU: turned back on,
    /// mpv resumes it from where it's reading, up to the whole buffer ahead,
    /// so it stayed silent for that long.
    pub fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.mpv()?.set("mute", yes_no(muted))
    }

    /// A subtitle track to show, or none.
    pub fn set_subtitles(&self, id: Option<i64>) -> Result<(), String> {
        self.mpv()?.set("sid", &id.map_or("no".to_string(), |id| id.to_string()))
    }

    /// Takes effect at once, on what's showing too.
    pub fn set_subtitle_style(&self, style: &SubtitleStyle) -> Result<(), String> {
        let mpv = self.mpv()?;
        style_options(style).iter().try_for_each(|(name, value)| mpv.set(name, value))
    }

    /// 1.0 is the stream's own volume, 1.5 the most.
    pub fn set_volume(&self, level: f64) -> Result<(), String> {
        let percent = (level.clamp(0.0, 1.5) * 100.0).round();
        self.mpv()?.set("volume", &percent.to_string())
    }

    pub fn set_compressor(&self, on: bool) -> Result<(), String> {
        self.mpv()?.set("af", if on { COMPRESSOR_FILTER } else { "" })
    }
}

/// Whether the file being loaded is a live stream, for the player's thread.
const LIVE: &str = "user-data/hydra/live";

fn yes_no(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

// ─── The player's thread ────────────────────────────────────────────────────

/// Player threads still running, so shutdown can wait for them to release
/// mpv and the GPU before the process ends (see lib.rs).
pub static LIVE_PLAYERS: AtomicUsize = AtomicUsize::new(0);

struct CountedThread;

impl CountedThread {
    fn new() -> Self {
        LIVE_PLAYERS.fetch_add(1, Ordering::SeqCst);
        CountedThread
    }
}

impl Drop for CountedThread {
    fn drop(&mut self) {
        LIVE_PLAYERS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a renderer gets to run a player with, on its thread.
pub struct PlayerThread {
    dll: PathBuf,
    bridge: Bridge,
    events: u32,
    running: Arc<AtomicBool>,
    ready: Sender<Result<Weak<Mpv>, String>>,
}

/// Starts a thread for `run`, which sets up mpv and a renderer, calls
/// PlayerThread::ready, and then draws for as long as PlayerThread::running.
/// Waits until it's ready.
pub fn spawn(
    dll: &Path,
    bridge: &Bridge,
    events: u32,
    video: Video,
    run: impl FnOnce(&PlayerThread) -> Result<(), String> + Send + 'static,
) -> Result<Player, String> {
    let running = Arc::new(AtomicBool::new(true));
    let (ready, is_ready) = channel();
    let thread =
        PlayerThread { dll: dll.to_path_buf(), bridge: bridge.clone(), events, running: running.clone(), ready };
    std::thread::spawn(move || {
        let _counted = CountedThread::new();
        if let Err(e) = run(&thread) {
            crate::log!("[player] {e}");
            let _ = thread.ready.send(Err(e));
        }
    });
    let mpv = is_ready.recv().map_err(|_| "the player's thread died".to_string())??;
    Ok(Player { mpv, running, video })
}

impl PlayerThread {
    pub fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// An mpv with Hydra's options plus these.
    pub fn create_mpv(&self, options: &[(&str, &str)]) -> Result<Arc<Mpv>, String> {
        Mpv::new(&self.dll, &[OPTIONS, options].concat())
    }

    /// The renderer is set up: `spawn` returns, and the page hears from mpv.
    pub fn ready(&self, mpv: &Arc<Mpv>) -> Events<'_> {
        mpv.request_errors();
        for (name, format) in [
            ("time-pos", Format::Double),
            ("duration", Format::Double),
            ("height", Format::Double),
            ("pause", Format::Flag),
            ("eof-reached", Format::Flag),
            ("hwdec-current", Format::String),
            ("demuxer-cache-duration", Format::Double),
            ("track-list", Format::String),
        ] {
            mpv.observe(name, format);
        }
        let _ = self.ready.send(Ok(Arc::downgrade(mpv)));
        Events {
            thread: self,
            position: PositionThrottle::default(),
            errors: String::new(),
            loaded: false,
            live: false,
            paused: false,
            catch_up: CatchUp::default(),
            buffer_sent: None,
            subtitles: None,
        }
    }

    /// To one of the page's channels.
    pub fn send(&self, channel: u32, payload: serde_json::Value) {
        self.bridge.send_event(channel, payload);
    }
}

/// Passes mpv's events on to the page.
pub struct Events<'a> {
    thread: &'a PlayerThread,
    position: PositionThrottle,
    /// mpv's error messages since the last file: the end of a file only says
    /// that it failed. yt-dlp's own explanation is among them.
    errors: String,
    /// Something has been loaded, so there's something to draw.
    pub loaded: bool,
    live: bool,
    paused: bool,
    catch_up: CatchUp,
    buffer_sent: Option<Instant>,
    /// The subtitles last sent: the track list changes with every track
    /// picked, audio included.
    subtitles: Option<(Vec<SubtitleTrack>, Option<i64>)>,
}

impl Events<'_> {
    /// Handles what's waiting.
    pub fn pump(&mut self, mpv: &Mpv) {
        for _ in 0..64 {
            match mpv.next_event() {
                Some(event) => self.handle(mpv, event),
                None => break,
            }
        }
    }

    fn send(&self, event: PlayerEvent) {
        event.send(&self.thread.bridge, self.thread.events);
    }

    fn handle(&mut self, mpv: &Mpv, event: Event) {
        match event {
            Event::Error { source, text } => {
                crate::log!("[mpv] {source}: {text}");
                if self.errors.len() < 4000 {
                    self.errors.push_str(&format!("{source}: {text}\n"));
                }
            }
            Event::FileLoaded => {
                self.loaded = true;
                // Comes back as JSON: "yes", quotes included.
                self.live = mpv.get(LIVE).is_some_and(|v| v.trim_matches('"') == "yes");
                self.catch_up = CatchUp::default();
                self.errors.clear();
                self.send(PlayerEvent::FileLoaded);
                self.ytdl_details(mpv);
                if let Some(id) = mpv.get("track-list").as_deref().and_then(original_audio) {
                    crate::log!("[player] playing the original audio (track {id}), not a dub");
                    let _ = mpv.set("aid", &id.to_string());
                }
            }
            Event::EndFile { failed: true } => self.fail(),
            Event::Property { name, value: Value::Double(seconds) } if name == "demuxer-cache-duration" => {
                self.buffered(mpv, seconds)
            }
            Event::Property { name, value: Value::String(tracks) } if name == "track-list" => {
                let found = subtitles(&tracks);
                if let Some((tracks, selected)) = found.clone().filter(|_| found != self.subtitles) {
                    self.subtitles = found;
                    self.send(PlayerEvent::Subtitles { tracks, selected });
                }
            }
            Event::Property { name, value } => {
                if let Value::Flag(paused) = value {
                    if name == "pause" {
                        self.paused = paused;
                    }
                }
                if let Some(event) = self.property(&name, value) {
                    self.send(event);
                }
            }
            Event::EndFile { failed: false } | Event::Other => {}
        }
    }

    /// Keeps a live stream close to its newest part (CatchUp), and tells the
    /// page how far behind it is about once a second.
    fn buffered(&mut self, mpv: &Mpv, seconds: f64) {
        if !self.live || self.paused {
            return;
        }
        if let Some(speed) = self.catch_up.update(Instant::now(), seconds) {
            let _ = mpv.set("speed", &speed.to_string());
        }
        if self.buffer_sent.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            self.buffer_sent = Some(Instant::now());
            self.send(PlayerEvent::Buffer { seconds, speed: self.catch_up.speed });
        }
    }

    /// Tells the page that playback failed, and why if mpv said so.
    pub fn fail(&mut self) {
        let error = crate::failure::describe(&std::mem::take(&mut self.errors));
        self.send(PlayerEvent::FileEnded { error });
    }

    fn property(&mut self, name: &str, value: Value) -> Option<PlayerEvent> {
        Some(match (name, value) {
            ("time-pos", Value::Double(seconds)) if self.position.should_send(seconds) => {
                PlayerEvent::TimeUpdate { seconds }
            }
            ("duration", Value::Double(seconds)) => PlayerEvent::DurationChange { seconds },
            ("duration", Value::None) => PlayerEvent::DurationChange { seconds: 0.0 },
            ("height", Value::Double(lines)) => PlayerEvent::Height { lines: lines as u32 },
            ("pause", Value::Flag(paused)) => PlayerEvent::PauseChange { paused },
            ("eof-reached", Value::Flag(true)) => PlayerEvent::Ended,
            ("hwdec-current", Value::String(hwdec)) if !hwdec.is_empty() => PlayerEvent::Decoder { hwdec },
            _ => return None,
        })
    }

    /// For a link that mpv's ytdl hook resolved (YouTube videos): what yt-dlp
    /// knows about it. Other streams don't have an uploader tag.
    fn ytdl_details(&mut self, mpv: &Mpv) {
        let Some(author) = mpv.get("metadata/by-key/uploader") else { return };
        // Only there when it's true.
        let live = mpv.get("metadata/by-key/ytdl_is_live").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        if live {
            self.live = true;
            for (name, value) in buffer_options(true) {
                let _ = mpv.set(name, value);
            }
        }
        let json: Option<serde_json::Value> = mpv
            .get("user-data/mpv/ytdl/json-subprocess-result/stdout")
            // As a property, yt-dlp's JSON output is itself a JSON string.
            .and_then(|output| serde_json::from_str::<String>(&output).ok())
            .and_then(|json| serde_json::from_str(&json).ok());
        self.send(PlayerEvent::Metadata {
            author: Some(author),
            title: mpv.get("media-title"),
            channel_url: mpv.get("metadata/by-key/channel_url"),
            live: Some(live),
            started: json.as_ref().filter(|_| live).and_then(|json| json["release_timestamp"].as_f64()),
        });
        let heights = json.map(|json| crate::quality::from_ytdl(&json)).unwrap_or_default();
        if !heights.is_empty() {
            self.send(PlayerEvent::Qualities { heights });
        }
    }
}

/// Live streams fall behind: mpv starts a few seconds back from the newest
/// part, and each time it runs dry, the stream picks up from where it was.
/// This keeps one about a second from the newest part it can have.
///
/// What mpv has in hand goes up by a part each time one comes in, and down
/// as it plays: the lowest point, just before the next part, is how much
/// closer to live it could be. Watched over a few parts (their length is
/// measured from those jumps), the speed follows how far that is from the
/// margin: a little faster when it could be closer, a little slower when
/// it's cutting it fine (some streams come in a bit slower than real time,
/// and a late part would make them stop).
/// The speed only ever glides, so the sound doesn't jump; mpv keeps the
/// pitch. Each time a stream runs dry anyway, it keeps more in hand.
struct CatchUp {
    /// What was buffered when, over the last few parts.
    samples: VecDeque<(Instant, f64)>,
    /// Since when it's been watching (again).
    since: Option<Instant>,
    /// The length of the stream's parts, in seconds, once seen.
    part: Option<f64>,
    /// Seconds kept in hand on top of MARGIN, since running dry.
    extra: f64,
    /// The speed it's playing at, and when that last changed.
    speed: f64,
    changed: Option<Instant>,
}

impl Default for CatchUp {
    fn default() -> Self {
        CatchUp { samples: VecDeque::new(), since: None, part: None, extra: 0.0, speed: 1.0, changed: None }
    }
}

impl CatchUp {
    /// Seconds kept in hand, so a part of the stream that comes late
    /// doesn't make it stop: at first half a part, between these, and at
    /// most MOST_MARGIN after running dry.
    const LEAST_MARGIN: f64 = 0.5;
    const MARGIN: f64 = 1.0;
    const MOST_MARGIN: f64 = 3.0;
    /// How much more it keeps in hand each time it runs dry.
    const DRY_STEP: f64 = 0.1;
    /// Speed per second of difference from the margin, within these limits.
    const PER_SECOND: f64 = 0.02;
    const SLOWEST: f64 = 0.97;
    const FASTEST: f64 = 1.08;
    /// Closer to the margin than this is close enough.
    const CLOSE_ENOUGH: f64 = 0.15;
    /// How much the speed can change per second.
    const GLIDE: f64 = 0.02;

    fn margin(&self) -> f64 {
        let first = self.part.map_or(Self::MARGIN, |part| (part / 2.0).clamp(Self::LEAST_MARGIN, Self::MARGIN));
        (first + self.extra).min(Self::MOST_MARGIN)
    }

    /// Watched over this long: two and a half parts.
    fn window(&self) -> Duration {
        Duration::from_secs_f64((self.part.unwrap_or(2.0) * 2.5).clamp(4.0, 20.0))
    }

    /// Returns the speed to play at, when that changes.
    fn update(&mut self, now: Instant, buffered: f64) -> Option<f64> {
        if buffered < 0.1 {
            // Ran dry (not just before the first part): keep more in hand,
            // and watch afresh.
            if !self.samples.is_empty() {
                self.extra = (self.extra + Self::DRY_STEP).min(Self::MOST_MARGIN - Self::LEAST_MARGIN);
                crate::log!("[player] a live stream ran dry; keeping {:.1}s in hand", self.margin());
            }
            self.samples.clear();
            self.since = Some(now);
            return self.set(now, 1.0);
        }
        if let Some(&(_, before)) = self.samples.back() {
            let rise = buffered - before;
            if rise > 0.3 {
                self.part = Some(self.part.map_or(rise, |part| part * 0.7 + rise * 0.3));
            }
        }
        let since = *self.since.get_or_insert(now);
        self.samples.push_back((now, buffered));
        let window = self.window();
        while self.samples.front().is_some_and(|(at, _)| now.duration_since(*at) > window) {
            self.samples.pop_front();
        }
        if now.duration_since(since) < window {
            return None;
        }
        let lowest = self.samples.iter().map(|(_, s)| *s).fold(f64::MAX, f64::min);
        let off = lowest - self.margin();
        // A stream that comes in steadily rather than in parts (a Twitch
        // relay) can be low on what's in hand and still fine: it's only
        // held back once it has run dry.
        let at_risk = self.part.is_some() || self.extra > 0.0;
        let target = if off.abs() < Self::CLOSE_ENOUGH || (off < 0.0 && !at_risk) {
            1.0
        } else {
            (1.0 + off * Self::PER_SECOND).clamp(Self::SLOWEST, Self::FASTEST)
        };
        let since_change = self.changed.map_or(1.0, |at| now.duration_since(at).as_secs_f64());
        let step = (Self::GLIDE * since_change).min(Self::GLIDE * 2.0);
        let speed = self.speed + (target - self.speed).clamp(-step, step);
        // Small steps only, in thousandths.
        let speed = (speed * 1000.0).round() / 1000.0;
        if speed == self.speed {
            return None;
        }
        self.set(now, speed)
    }

    fn set(&mut self, now: Instant, speed: f64) -> Option<f64> {
        (self.speed != speed).then(|| {
            self.speed = speed;
            self.changed = Some(now);
            speed
        })
    }
}

/// Limits position events (time-pos changes every frame) to about two a
/// second, plus one right after a jump.
#[derive(Default)]
struct PositionThrottle {
    last: Option<(Instant, f64)>,
}

impl PositionThrottle {
    fn should_send(&mut self, seconds: f64) -> bool {
        let send = match self.last {
            None => true,
            Some((at, prev)) => at.elapsed() >= Duration::from_millis(500) || (seconds - prev).abs() > 2.0,
        };
        if send {
            self.last = Some((Instant::now(), seconds));
        }
        send
    }
}

/// The audio track to switch to, if the one playing isn't the original. Some
/// YouTube videos come with dubs YouTube made itself ("… - dubbed-auto"),
/// which the master manifest lists first; a browser plays the original
/// ("… - original").
/// The subtitle tracks in mpv's track list, and the one showing.
fn subtitles(tracks: &str) -> Option<(Vec<SubtitleTrack>, Option<i64>)> {
    let tracks: serde_json::Value = serde_json::from_str(tracks).ok()?;
    let subs: Vec<_> = tracks.as_array()?.iter().filter(|t| t["type"] == "sub").collect();
    let text = |t: &serde_json::Value, key: &str| t[key].as_str().filter(|s| !s.is_empty()).map(String::from);
    let list = subs
        .iter()
        .filter_map(|t| {
            Some(SubtitleTrack {
                id: t["id"].as_i64()?,
                title: text(t, "title"),
                lang: text(t, "lang"),
                captions: t["codec"] == "eia_608",
            })
        })
        .collect();
    let selected = subs.iter().find(|t| t["selected"] == true).and_then(|t| t["id"].as_i64());
    Some((list, selected))
}

fn original_audio(tracks: &str) -> Option<i64> {
    let tracks: serde_json::Value = serde_json::from_str(tracks).ok()?;
    let audio: Vec<_> = tracks.as_array()?.iter().filter(|t| t["type"] == "audio").collect();
    let title = |t: &&serde_json::Value| t["title"].as_str().unwrap_or_default().to_owned();
    let original = audio.iter().find(|t| title(t).ends_with("- original"));
    let undubbed = || audio.iter().find(|t| !title(t).contains("dubbed"));
    let selected = audio.iter().find(|t| t["selected"] == true);
    let wanted = match selected {
        Some(s) if original.is_some() => original.filter(|o| o["id"] != s["id"])?,
        Some(s) if title(s).contains("dubbed") => undubbed()?,
        _ => return None,
    };
    wanted["id"].as_i64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_the_subtitles() {
        let style = |color: &str, background: &str| SubtitleStyle {
            scale: 1.25,
            color: color.into(),
            background: background.into(),
            box_opacity: 0.6,
            position: 8.0,
        };
        let options = |s| style_options(&s).into_iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(" ");
        assert_eq!(
            options(style("#ffeb3b", "box")),
            "sub-scale=1.25 sub-color=#ffeb3b sub-border-style=background-box sub-outline-size=3 sub-back-color=#99000000 sub-pos=92"
        );
        assert!(options(style("#fff", "none")).contains("sub-color=#ffffff sub-border-style=outline-and-shadow sub-outline-size=0"));
        assert!(options(style("red;x", "outline")).contains("sub-color=#ffffff sub-border-style=outline-and-shadow sub-outline-size=3"));
        let extreme = SubtitleStyle { scale: 9.0, position: 90.0, box_opacity: 2.0, ..style("#000000", "box") };
        assert_eq!(&style_options(&extreme)[0].1, "2");
        assert_eq!(&style_options(&extreme)[4].1, "#ff000000");
        assert_eq!(&style_options(&extreme)[5].1, "50");
    }

    #[test]
    fn lists_the_subtitles() {
        let tracks = r#"[
            {"id": 1, "type": "video", "selected": true},
            {"id": 1, "type": "audio", "selected": true, "lang": "eng"},
            {"id": 1, "type": "sub", "lang": "eng", "title": "English (SDH)", "selected": false},
            {"id": 2, "type": "sub", "lang": "fra", "selected": true},
            {"id": 3, "type": "sub", "title": "", "codec": "eia_608"}
        ]"#;
        let (list, selected) = subtitles(tracks).unwrap();
        let track = |id, title: Option<&str>, lang: Option<&str>, captions| SubtitleTrack {
            id,
            title: title.map(String::from),
            lang: lang.map(String::from),
            captions,
        };
        assert_eq!(
            list,
            [track(1, Some("English (SDH)"), Some("eng"), false), track(2, None, Some("fra"), false), track(3, None, None, true)]
        );
        assert_eq!(selected, Some(2));
        assert_eq!(subtitles(r#"[{"id": 1, "type": "video"}]"#), Some((vec![], None)));
        assert_eq!(subtitles("nonsense"), None);
    }

    #[test]
    fn live_streams_glide_to_a_safe_margin() {
        let start = Instant::now();
        let at = |s: f64| start + Duration::from_secs_f64(s);
        // Parts of 2 s arriving as they're due: in hand, low to low + 2.
        let sawtooth = |t: f64, low: f64| if (t / 2.0).floor() % 2.0 == 0.0 { low + 2.0 } else { low };
        let run = |c: &mut CatchUp, from: u32, to: u32, low: f64| {
            let mut speeds = Vec::new();
            for i in from * 4..to * 4 {
                let t = i as f64 / 4.0;
                if let Some(speed) = c.update(at(t), sawtooth(t, low)) {
                    speeds.push(speed);
                }
            }
            speeds
        };

        // 9 s more than the margin: speeds up, a little at a time.
        let mut c = CatchUp::default();
        let speeds = run(&mut c, 0, 60, 10.0);
        assert!((c.part.unwrap() - 2.0).abs() < 0.1, "parts of {:?} s", c.part);
        assert!(!speeds.is_empty());
        assert!(speeds.windows(2).all(|w| (w[1] - w[0]).abs() <= 0.011), "glides: {speeds:?}");
        assert_eq!(c.speed, CatchUp::FASTEST);

        // At the margin: normal speed again, gliding there.
        let speeds = run(&mut c, 60, 120, 1.1);
        assert_eq!(c.speed, 1.0, "{speeds:?}");

        // Cutting it fine: a little slower.
        let mut c = CatchUp::default();
        run(&mut c, 0, 60, 0.4);
        assert!(c.speed < 1.0 && c.speed >= CatchUp::SLOWEST, "{}", c.speed);

        // Running dry: normal speed, and more in hand from then on.
        assert_eq!(c.margin(), 1.0, "half a part, of 2 s");
        assert_eq!(c.update(at(60.0), 0.0), Some(1.0));
        assert!((c.margin() - 1.1).abs() < 1e-9, "{}", c.margin());
        assert_eq!(c.update(at(60.1), 0.0), None, "nothing in hand yet: not counted twice");
        // Coming in steadily, with little in hand: no reason to hold back.
        let mut steady = CatchUp::default();
        for i in 0..240 {
            assert_eq!(steady.update(at(i as f64 / 4.0), 0.6), None);
        }
        // Short parts: a smaller margin.
        c.part = Some(1.0);
        c.extra = 0.0;
        assert_eq!(c.margin(), CatchUp::LEAST_MARGIN);
    }

    #[test]
    fn position_events_are_limited_but_jumps_get_through() {
        let mut t = PositionThrottle::default();
        assert!(t.should_send(10.0));
        assert!(!t.should_send(10.04));
        assert!(t.should_send(40.0), "a skip forward");
        assert!(t.should_send(5.0), "a skip back");
        std::thread::sleep(Duration::from_millis(520));
        assert!(t.should_send(5.5));
    }

    #[test]
    fn plays_the_original_audio_not_a_dub() {
        let tracks = |list: &[(i64, &str, bool)]| {
            let list: Vec<_> = list
                .iter()
                .map(|(id, title, selected)| serde_json::json!({ "id": id, "type": "audio", "title": title, "selected": selected }))
                .chain([serde_json::json!({ "id": 1, "type": "video", "selected": true })])
                .collect();
            serde_json::Value::from(list).to_string()
        };
        let dubbed = [(9, "Deutsch (Deutschland) - dubbed-auto", true), (10, "es-US - dubbed-auto", false), (16, "American English - original", false)];
        assert_eq!(original_audio(&tracks(&dubbed)), Some(16));
        let unmarked = [(1, "Deutsch - dubbed-auto", true), (2, "English", false)];
        assert_eq!(original_audio(&tracks(&unmarked)), Some(2));
        assert_eq!(original_audio(&tracks(&[(16, "American English - original", true), (9, "Deutsch - dubbed-auto", false)])), None);
        assert_eq!(original_audio(&tracks(&[(1, "", true)])), None);
        assert_eq!(original_audio(&tracks(&[])), None);
    }
}
