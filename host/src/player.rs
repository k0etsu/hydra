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
    /// Twitch started an ad break, which the stream skips by stopping until
    /// it's over: its length in seconds, 0 if not known (relay.rs).
    AdBreak { seconds: u32 },
    /// A live stream: how many seconds of it mpv has that haven't played
    /// yet, and whether it's playing a little fast to catch up (CatchUp).
    Buffer { seconds: f64, catching_up: bool },
    /// Channel name and stream title, from streamlink or yt-dlp.
    /// channel_url: YouTube only, so a tile opened from a video link can be
    /// favorited as its channel.
    /// live: whether it's a live stream rather than a video (VOD), when
    /// known. mpv can't tell: it reports live HLS as seekable, with the
    /// playlist window as its duration.
    Metadata { author: Option<String>, title: Option<String>, channel_url: Option<String>, live: Option<bool> },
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
            }
            Event::EndFile { failed: true } => self.fail(),
            Event::Property { name, value: Value::Double(seconds) } if name == "demuxer-cache-duration" => {
                self.buffered(mpv, seconds)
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
            self.send(PlayerEvent::Buffer { seconds, catching_up: self.catch_up.fast() });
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
        self.send(PlayerEvent::Metadata {
            author: Some(author),
            title: mpv.get("media-title"),
            channel_url: mpv.get("metadata/by-key/channel_url"),
            live: Some(live),
        });
        let heights = mpv
            .get("user-data/mpv/ytdl/json-subprocess-result/stdout")
            // As a property, yt-dlp's JSON output is itself a JSON string.
            .and_then(|output| serde_json::from_str::<String>(&output).ok())
            .and_then(|json| serde_json::from_str(&json).ok())
            .map(|json| crate::quality::from_ytdl(&json))
            .unwrap_or_default();
        if !heights.is_empty() {
            self.send(PlayerEvent::Qualities { heights });
        }
    }
}

/// Live streams fall behind: mpv starts a few seconds back from the newest
/// part, and each time it runs dry, the stream picks up from where it was.
/// This watches what mpv has that hasn't played yet. If over a few seconds
/// that never got below a safe margin, the stream could be that much closer
/// to live, so it plays faster until it's down to the margin: noticeably when
/// it's far behind, hardly for the last bit. mpv keeps the pitch.
#[derive(Default)]
struct CatchUp {
    /// What was buffered when, over the last WINDOW.
    samples: VecDeque<(Instant, f64)>,
    /// Since when it's been watching (again).
    since: Option<Instant>,
    /// The speed it's playing at.
    speed: Option<f64>,
}

impl CatchUp {
    /// Long enough to see the lowest point of most streams, just before their
    /// next part comes in.
    const WINDOW: Duration = Duration::from_secs(6);
    /// Seconds kept in hand, so a part of the stream that comes late
    /// doesn't make it stop.
    const MARGIN: f64 = 1.0;
    /// Catching up starts when it could be this much closer.
    const START_OVER: f64 = 0.5;
    /// (more to catch up on than, speed)
    const SPEEDS: [(f64, f64); 2] = [(2.0, 1.15), (0.0, 1.08)];

    fn fast(&self) -> bool {
        self.speed.is_some()
    }

    /// Returns the speed to play at, when that changes.
    fn update(&mut self, now: Instant, buffered: f64) -> Option<f64> {
        if buffered < 0.1 {
            // Ran dry: it's as close as it gets for now. Watch afresh.
            self.samples.clear();
            self.since = Some(now);
            return self.set(None);
        }
        let since = *self.since.get_or_insert(now);
        self.samples.push_back((now, buffered));
        while self.samples.front().is_some_and(|(at, _)| now.duration_since(*at) > Self::WINDOW) {
            self.samples.pop_front();
        }
        if self.fast() && buffered < Self::MARGIN {
            return self.set(None);
        }
        if now.duration_since(since) < Self::WINDOW {
            return None;
        }
        let spare = self.samples.iter().map(|(_, s)| *s).fold(f64::MAX, f64::min) - Self::MARGIN;
        if !self.fast() && spare < Self::START_OVER {
            return None;
        }
        let speed = Self::SPEEDS.iter().find(|(over, _)| spare > *over).map(|(_, speed)| *speed);
        // Fast already: down to the margin before going back to normal.
        self.set(speed.or(self.speed))
    }

    fn set(&mut self, speed: Option<f64>) -> Option<f64> {
        (self.speed != speed).then(|| {
            self.speed = speed;
            speed.unwrap_or(1.0)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_streams_catch_up_to_a_safe_margin() {
        let start = Instant::now();
        let at = |s: f64| start + Duration::from_secs_f64(s);
        // Parts of 2 s arriving as they're due: in hand, low to low + 2.
        let sawtooth = |t: f64, low: f64| if t % 2.0 == 0.0 { low + 2.0 } else { low };

        // 10 s to spare: fast, then less fast, then normal at the margin.
        let mut c = CatchUp::default();
        for t in 0..6 {
            assert_eq!(c.update(at(t as f64), sawtooth(t as f64, 11.0)), None, "watches a moment first");
        }
        assert_eq!(c.update(at(6.0), 13.0), Some(1.15));
        assert_eq!(c.update(at(7.0), 11.0), None);
        assert_eq!(c.update(at(8.0), 2.5), Some(1.08), "less to go");
        assert_eq!(c.update(at(14.0), 1.5), None);
        assert_eq!(c.update(at(15.0), 0.9), Some(1.0), "down to the margin");
        for t in 16..60 {
            assert_eq!(c.update(at(t as f64), sawtooth(t as f64, 1.2)), None, "close enough");
        }

        // Running dry starts over: no catching up right after.
        let mut c = CatchUp::default();
        assert_eq!(c.update(at(0.0), 0.0), None);
        for t in 1..6 {
            assert_eq!(c.update(at(t as f64), 2.0), None);
        }
        assert_eq!(c.update(at(6.0), 2.0), Some(1.08));
        assert_eq!(c.update(at(7.0), 0.0), Some(1.0));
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
}
