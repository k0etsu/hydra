//! libmpv FFI + per-tile software-render playback.
//!
//! Mirrors the approach in xivod-local's `src/main/mpv.ts`: mpv decodes into
//! an in-memory RGBA pixel buffer via MPV_RENDER_API_TYPE_SW instead of
//! opening a native window, so N instances can run concurrently with no
//! window Z-order/compositing to manage. Frames are pushed to the frontend
//! over a binary Tauri IPC channel and painted onto a <canvas>.

use std::ffi::{c_void, CString};
use std::os::raw::{c_char, c_double, c_int};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use libloading::Library;

use crate::bridge::Bridge;

// ─── mpv C API constants ────────────────────────────────────────────────────

const MPV_FORMAT_STRING: c_int = 1;
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_DOUBLE: c_int = 5;

const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

const MPV_RENDER_PARAM_INVALID: c_int = 0;
const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;
const MPV_RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

// mpv_event_end_file: reason is first field, ABI-stable across mpv versions.
// MPV_END_FILE_REASON_EOF=0, STOP=2, QUIT=3, ERROR=4, REDIRECT=5.
const MPV_END_FILE_REASON_ERROR: c_int = 4;
#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
}

// mpv_render_param: { type: i32, _pad: i32, data: *mut c_void } — 16 bytes on x64
#[repr(C)]
struct MpvRenderParam {
    param_type: c_int,
    _pad: c_int,
    data: *mut c_void,
}

// ─── raw function signatures ────────────────────────────────────────────────

type MpvCreate = unsafe extern "C" fn() -> *mut c_void;
type MpvInitialize = unsafe extern "C" fn(*mut c_void) -> c_int;
type MpvTerminateDestroy = unsafe extern "C" fn(*mut c_void);
type MpvSetOptionString =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type MpvSetPropertyString =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
pub type MpvObserveProperty =
    unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int) -> c_int;
type MpvWaitEvent = unsafe extern "C" fn(*mut c_void, c_double) -> *mut MpvEvent;
type MpvCommandString = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
pub type MpvRequestLogMessages = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
pub(crate) const MPV_EVENT_LOG_MESSAGE: c_int = 2;

#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

/// Collects mpv's error messages while a file loads, as END_FILE itself only
/// says "loading failed". yt-dlp's own explanation is among them.
#[derive(Default)]
pub(crate) struct LoadErrors(String);

impl LoadErrors {
    /// data: a LOG_MESSAGE event's (requested at level "error").
    pub(crate) unsafe fn add(&mut self, data: *const c_void) {
        if data.is_null() {
            return;
        }
        let msg = unsafe { &*(data as *const MpvEventLogMessage) };
        let text = |p: *const c_char| unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy();
        let line = format!("{}: {}", text(msg.prefix), text(msg.text).trim_end());
        crate::log!("[mpv] {line}");
        if self.0.len() < 4000 {
            self.0.push_str(&line);
            self.0.push('\n');
        }
    }

    /// The failure for the page; starts over for the next file.
    pub(crate) fn take(&mut self) -> String {
        crate::failure::describe(&std::mem::take(&mut self.0))
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// Limits playback-position events (time-pos changes every frame) to about
/// two a second, plus one right after a jump (a seek), per player.
#[derive(Default)]
pub(crate) struct PositionThrottle {
    last: Option<(std::time::Instant, f64)>,
}

impl PositionThrottle {
    pub(crate) fn should_send(&mut self, seconds: f64) -> bool {
        let send = match self.last {
            None => true,
            Some((at, prev)) => at.elapsed() >= std::time::Duration::from_millis(500) || (seconds - prev).abs() > 2.0,
        };
        if send {
            self.last = Some((std::time::Instant::now(), seconds));
        }
        send
    }
}

/// Player threads (both renderers) still running, so shutdown can wait for
/// them to release mpv and the GPU before the process ends (see lib.rs).
pub(crate) static LIVE_PLAYERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts its thread in LIVE_PLAYERS for as long as it's alive.
pub(crate) struct PlayerThread;

impl PlayerThread {
    pub(crate) fn start() -> Self {
        LIVE_PLAYERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        PlayerThread
    }
}

impl Drop for PlayerThread {
    fn drop(&mut self) {
        LIVE_PLAYERS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// mpv's hwdec setting: `HYDRA_HWDEC` if set (to try a specific decoder),
/// else `default`.
pub(crate) fn hwdec_option(default: &str) -> String {
    std::env::var("HYDRA_HWDEC").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

/// How much a player keeps in memory: ahead of what's playing, and behind it
/// for skipping back. A live stream only ever has a few seconds ahead, and
/// can't be skipped. 64 MiB is about 90 s of 1080p60, 32 MiB half that.
pub(crate) fn buffer_options(live: bool) -> [(&'static str, &'static str); 2] {
    let (ahead, behind) = if live { ("32MiB", "0") } else { ("64MiB", "32MiB") };
    [("demuxer-max-bytes", ahead), ("demuxer-max-back-bytes", behind)]
}

/// MPV_FORMAT_STRING property data: a pointer to a C string.
pub(crate) unsafe fn property_string(data: *mut c_void) -> Option<String> {
    let s = unsafe { *(data as *const *const c_char) };
    (!s.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(s) }.to_string_lossy().into_owned())
}

pub type MpvGetPropertyString = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char;
pub type MpvFree = unsafe extern "C" fn(*mut c_void);
type MpvRenderContextCreate =
    unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *mut MpvRenderParam) -> c_int;
type MpvRenderContextRender = unsafe extern "C" fn(*mut c_void, *mut MpvRenderParam) -> c_int;
type MpvRenderContextUpdate = unsafe extern "C" fn(*mut c_void) -> u64;
type MpvRenderContextReportSwap = unsafe extern "C" fn(*mut c_void);
type MpvRenderContextFree = unsafe extern "C" fn(*mut c_void);

struct LibMpv {
    _lib: Library,
    create: MpvCreate,
    initialize: MpvInitialize,
    terminate_destroy: MpvTerminateDestroy,
    set_option_string: MpvSetOptionString,
    set_property_string: MpvSetPropertyString,
    observe_property: MpvObserveProperty,
    wait_event: MpvWaitEvent,
    request_log_messages: MpvRequestLogMessages,
    command_string: MpvCommandString,
    get_property_string: MpvGetPropertyString,
    free: MpvFree,
    render_context_create: MpvRenderContextCreate,
    render_context_render: MpvRenderContextRender,
    render_context_update: MpvRenderContextUpdate,
    render_context_report_swap: MpvRenderContextReportSwap,
    render_context_free: MpvRenderContextFree,
}

// Safety: all mpv_handle/render_context usage in this module is confined to
// one dedicated thread per instance; the Library itself is never unloaded
// while any handle derived from it is alive.
unsafe impl Send for LibMpv {}
unsafe impl Sync for LibMpv {}

unsafe fn load_libmpv(dll_path: &PathBuf) -> Result<LibMpv, String> {
    let lib = unsafe { Library::new(dll_path) }
        .map_err(|e| format!("failed to load libmpv-2.dll at {:?}: {e}", dll_path))?;
    macro_rules! sym {
        ($name:literal) => {
            unsafe {
                *lib.get::<_>($name).map_err(|e| {
                    format!(
                        "missing symbol {}: {e}",
                        String::from_utf8_lossy($name)
                    )
                })?
            }
        };
    }
    Ok(LibMpv {
        create: sym!(b"mpv_create\0"),
        initialize: sym!(b"mpv_initialize\0"),
        terminate_destroy: sym!(b"mpv_terminate_destroy\0"),
        set_option_string: sym!(b"mpv_set_option_string\0"),
        set_property_string: sym!(b"mpv_set_property_string\0"),
        observe_property: sym!(b"mpv_observe_property\0"),
        wait_event: sym!(b"mpv_wait_event\0"),
        request_log_messages: sym!(b"mpv_request_log_messages\0"),
        command_string: sym!(b"mpv_command_string\0"),
        get_property_string: sym!(b"mpv_get_property_string\0"),
        free: sym!(b"mpv_free\0"),
        render_context_create: sym!(b"mpv_render_context_create\0"),
        render_context_render: sym!(b"mpv_render_context_render\0"),
        render_context_update: sym!(b"mpv_render_context_update\0"),
        render_context_report_swap: sym!(b"mpv_render_context_report_swap\0"),
        render_context_free: sym!(b"mpv_render_context_free\0"),
        _lib: lib,
    })
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

static LIBMPV: OnceLock<Arc<LibMpv>> = OnceLock::new();

/// Loads libmpv-2.dll once for the process lifetime and caches it; every
/// MpvInstance and command call shares the same Arc<LibMpv>.
fn get_libmpv(dll_path: &PathBuf) -> Result<Arc<LibMpv>, String> {
    if let Some(lib) = LIBMPV.get() {
        return Ok(lib.clone());
    }
    let lib = Arc::new(unsafe { load_libmpv(dll_path) }?);
    let _ = LIBMPV.set(lib.clone());
    Ok(lib)
}

// ─── frame payload sent to the frontend ─────────────────────────────────────

// Reverted JPEG encoding (tried to cut IPC/paint cost, which does scale with
// tile size) — in practice the pure-Rust encoder's per-frame CPU cost (no
// system libjpeg-turbo available; that needs cmake, which isn't installed
// here) was worse than the transfer cost it was meant to save, on top of an
// already CPU-constrained pipeline (vd-lavc-threads=2 × N concurrent tiles).
// Back to raw RGBA; revisit with a SIMD encoder (turbojpeg) if cmake is
// ever available, or by only encoding for tiles above some size threshold.
//
// Base64 wrapping is new with the Option B IPC bridge (bridge.rs): unlike
// Tauri's Channel<Response>, which could ship a raw binary payload straight
// through wry's ipc:// protocol, WebView2's PostWebMessageAsJson only
// carries JSON — there is no equivalent raw-bytes path available to this
// window. Known regression vs. the old transport, revisit if it shows up as
// a bottleneck (e.g. a WebView2 custom scheme handler serving raw bytes).
fn encode_frame(width: u32, height: u32, pixels: &[u8]) -> serde_json::Value {
    use base64::Engine;
    serde_json::json!({
        "width": width,
        "height": height,
        "data": base64::engine::general_purpose::STANDARD.encode(pixels),
    })
}

#[derive(Clone, serde::Serialize)]
#[serde(tag = "event", content = "data")]
pub enum MpvEventMsg {
    /// Which renderer the tile got ("gpu" or "sw"), as soon as it's known.
    Renderer { renderer: &'static str },
    FileLoaded,
    /// Loading failed or the stream broke off. error: see failure.rs.
    FileEnded { error: String },
    TimeUpdate { seconds: f64 },
    DurationChange { seconds: f64 },
    PauseChange { paused: bool },
    /// The decoder mpv is using: a hwdec name like "nvdec" or
    /// "d3d11va-copy", or "no" for software decoding.
    Decoder { hwdec: String },
    /// The height of the picture being played, in lines (0: none yet).
    Height { lines: u32 },
    /// Played to the end. With keep-open, mpv just holds the last frame
    /// when a live stream finishes (no END_FILE), so this is the only sign.
    Ended,
    /// The heights the stream comes in, best first.
    Qualities { heights: Vec<u32> },
    /// Channel name and stream title, from streamlink (Twitch, see
    /// commands.rs) or mpv's ytdl hook (YouTube, see ytdl_metadata).
    /// channel_url: YouTube only — lets a tile opened from a video link be
    /// favorited as its channel.
    /// live: whether it's a live stream rather than a video (VOD), when
    /// known. mpv can't tell: it reports live HLS as seekable, with the
    /// playlist window as its duration.
    Metadata { author: Option<String>, title: Option<String>, channel_url: Option<String>, live: Option<bool> },
}

fn get_property(get: MpvGetPropertyString, free: MpvFree, mpv: *mut c_void, name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let ptr = unsafe { get(mpv, name.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let value = unsafe { std::ffi::CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
    unsafe { free(ptr as *mut c_void) };
    Some(value).filter(|v| !v.is_empty())
}

/// The qualities of a video mpv's ytdl hook resolved, from the yt-dlp output
/// it keeps. Read right after FILE_LOADED.
pub fn ytdl_qualities(get: MpvGetPropertyString, free: MpvFree, mpv: *mut c_void) -> Option<MpvEventMsg> {
    let json = get_property(get, free, mpv, "user-data/mpv/ytdl/json-subprocess-result/stdout")?;
    // As a property, that output is itself a JSON string.
    let json: String = serde_json::from_str(&json).ok()?;
    let heights = crate::quality::from_ytdl(&serde_json::from_str(&json).ok()?);
    (!heights.is_empty()).then_some(MpvEventMsg::Qualities { heights })
}

/// Read right after FILE_LOADED. Only files mpv's ytdl hook resolved
/// (YouTube) carry an `uploader` tag; for anything else (Twitch's bare HLS
/// URLs) media-title is just the URL, so report nothing rather than clobber
/// streamlink's metadata.
pub fn ytdl_metadata(get: MpvGetPropertyString, free: MpvFree, mpv: *mut c_void) -> Option<MpvEventMsg> {
    let author = get_property(get, free, mpv, "metadata/by-key/uploader")?;
    let title = get_property(get, free, mpv, "media-title");
    let channel_url = get_property(get, free, mpv, "metadata/by-key/channel_url");
    // yt-dlp's is_live, which the ytdl hook keeps as a tag only when it's
    // true. The uploader above shows the hook resolved this file, so without
    // the tag it's a video.
    let live = Some(
        get_property(get, free, mpv, "metadata/by-key/ytdl_is_live").is_some_and(|v| v.eq_ignore_ascii_case("true")),
    );
    Some(MpvEventMsg::Metadata { author: Some(author), title, channel_url, live })
}

/// Wraps a raw mpv handle so it can live inside an Arc<Mutex<_>> shared
/// across threads. Safe because all dereferences go through libmpv's
/// documented-thread-safe client API.
#[derive(Clone, Copy)]
struct RawHandle(*mut c_void);
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

pub struct MpvInstance {
    handle: Arc<Mutex<RawHandle>>,
    running: Arc<AtomicBool>,
    size: Arc<Mutex<(u32, u32)>>,
    frame_pending: Arc<AtomicBool>,
    dll_path: PathBuf,
}

// The raw mpv_handle pointer is only ever touched from the single worker
// thread spawned in `spawn`; Send/Sync are needed only to store it in
// Tauri's managed state map.
unsafe impl Send for MpvInstance {}
unsafe impl Sync for MpvInstance {}

impl MpvInstance {
    pub fn spawn(
        dll_path: PathBuf,
        bridge: Bridge,
        frames_channel: u32,
        events_channel: u32,
    ) -> Result<Self, String> {
        let handle: Arc<Mutex<RawHandle>> = Arc::new(Mutex::new(RawHandle(std::ptr::null_mut())));
        let running = Arc::new(AtomicBool::new(true));
        let size = Arc::new(Mutex::new((1u32, 1u32)));
        let frame_pending = Arc::new(AtomicBool::new(false));

        let handle_for_thread = handle.clone();
        let running_for_thread = running.clone();
        let size_for_thread = size.clone();
        let frame_pending_for_thread = frame_pending.clone();
        let bridge_for_thread = bridge.clone();

        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let dll_path_for_instance = dll_path.clone();

        thread::spawn(move || {
            let _alive = PlayerThread::start();
            let api = match get_libmpv(&dll_path) {
                Ok(a) => a,
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            };

            let mpv = unsafe { (api.create)() };
            if mpv.is_null() {
                let _ = init_tx.send(Err("mpv_create failed".into()));
                return;
            }

            // Hardware decoders that copy frames back to system memory,
            // which the sw render API needs (see the hwdec comment below):
            // the one every modern GPU has first. nvdec-copy takes a little
            // less CPU, but four times the video memory (see gpu_video.rs).
            let hwdec = hwdec_option("d3d11va-copy,nvdec-copy,dxva2-copy");
            let opts: &[(&str, &str)] = &[
                ("keep-open", "yes"),
                // Hold the last frame without pausing: that pause would carry over
                // to the next load (a reload, or a channel coming back live).
                ("keep-open-pause", "no"),
                ("idle", "yes"),
                ("config", "no"),
                ("terminal", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                // Lets the volume slider go to 150% (mpv's default cap is 130).
                ("volume-max", "150"),
                // YouTube live only offers separate audio and video tracks. By
                // default the ytdl hook opens them as two streams stitched together,
                // each with its own start offset, which left video ~0.5-1s behind
                // audio. The master HLS manifest plays both from one demuxer on one
                // timeline.
                ("script-opts", "ytdl_hook-use_manifests=yes"),
                // Media keys (play/pause/next) and the Windows media overlay must
                // never control Hydra. Older mpv builds without these options just
                // reject them.
                ("input-media-keys", "no"),
                ("media-controls", "no"),
                // "-copy" hwdec variants decode on the GPU then copy the
                // frame back to system memory, which the sw render API
                // needs — cuts CPU decode load a lot with several
                // concurrent tiles, vs. hwdec=no (fully CPU-bound decode).
                ("hwdec", hwdec.as_str()),
                ("vo", "libmpv"),
                // xivod-local never needed these: it plays one local file at
                // a time, decoded from disk with no other instance competing
                // for CPU. We run N concurrent *live network* decodes, so:
                // - ffmpeg's default per-decoder thread count is generous
                //   (scales with core count); N instances each spinning up
                //   that many threads causes real contention/context-switch
                //   overhead a single-instance player never sees. Cap it.
                ("vd-lavc-threads", "2"),
                // Explicit rather than relying on mpv's default — drop
                // decoded frames to keep up with the live edge instead of
                // letting a momentary stall (common with several tiles
                // competing for CPU) snowball into growing desync/backlog.
                ("framedrop", "vo"),
                // Sizes: buffer_options. cache-pause=no: when the buffer runs
                // dry for a moment, keep playing whatever comes and let
                // framedrop catch up, instead of freezing.
                ("cache", "yes"),
                ("cache-pause", "no"),
                // Some CDN edges stall mid-stream (data trickles in, cache
                // fills, but decode position barely advances) with no error
                // — mpv has no default timeout for this. Give up after 10s
                // of no progress so FileEnded actually fires and the
                // frontend's reconnect logic can retry against a
                // (hopefully different) edge instead of hanging.
                ("network-timeout", "10"),
            ];
            for (k, v) in opts {
                unsafe {
                    (api.set_option_string)(mpv, cstr(k).as_ptr(), cstr(v).as_ptr());
                }
            }

            let init_err = unsafe { (api.initialize)(mpv) };
            if init_err != 0 {
                let _ = init_tx.send(Err(format!("mpv_initialize failed: {init_err}")));
                return;
            }

            unsafe {
                (api.request_log_messages)(mpv, cstr("error").as_ptr());
                (api.observe_property)(mpv, 1, cstr("time-pos").as_ptr(), MPV_FORMAT_DOUBLE);
                (api.observe_property)(mpv, 2, cstr("duration").as_ptr(), MPV_FORMAT_DOUBLE);
                (api.observe_property)(mpv, 3, cstr("pause").as_ptr(), MPV_FORMAT_FLAG);
                (api.observe_property)(mpv, 4, cstr("eof-reached").as_ptr(), MPV_FORMAT_FLAG);
                (api.observe_property)(mpv, 5, cstr("hwdec-current").as_ptr(), MPV_FORMAT_STRING);
                (api.observe_property)(mpv, 6, cstr("height").as_ptr(), MPV_FORMAT_DOUBLE);
            }

            let api_type = cstr("sw");
            let mut init_params = [
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_API_TYPE,
                    _pad: 0,
                    data: api_type.as_ptr() as *mut c_void,
                },
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_INVALID,
                    _pad: 0,
                    data: std::ptr::null_mut(),
                },
            ];
            let mut render_ctx: *mut c_void = std::ptr::null_mut();
            let rc_err = unsafe {
                (api.render_context_create)(&mut render_ctx, mpv, init_params.as_mut_ptr())
            };
            if rc_err != 0 {
                let _ = init_tx.send(Err(format!("mpv_render_context_create failed: {rc_err}")));
                unsafe { (api.terminate_destroy)(mpv) };
                return;
            }

            *handle_for_thread.lock().unwrap() = RawHandle(mpv);
            let _ = init_tx.send(Ok(()));

            let mut pixel_buf: Vec<u8> = Vec::new();
            let mut cur_w = 0u32;
            let mut cur_h = 0u32;
            let mut file_opened = false;
            let mut pending_since: Option<Instant> = None;

            let mut position_throttle = PositionThrottle::default();
            let mut load_errors = LoadErrors::default();
            while running_for_thread.load(Ordering::Relaxed) {
                for _ in 0..64 {
                    let ev_ptr = unsafe { (api.wait_event)(mpv, 0.0) };
                    if ev_ptr.is_null() {
                        break;
                    }
                    let ev = unsafe { &*ev_ptr };
                    if ev.event_id == MPV_EVENT_NONE {
                        break;
                    }
                    match ev.event_id {
                        MPV_EVENT_LOG_MESSAGE => unsafe { load_errors.add(ev.data) },
                        MPV_EVENT_FILE_LOADED => {
                            file_opened = true;
                            load_errors.clear();
                            bridge_for_thread.send_event(
                                events_channel,
                                serde_json::to_value(MpvEventMsg::FileLoaded).unwrap(),
                            );
                            if let Some(meta) = ytdl_metadata(api.get_property_string, api.free, mpv) {
                                if matches!(meta, MpvEventMsg::Metadata { live: Some(true), .. }) {
                                    for (k, v) in buffer_options(true) {
                                        unsafe { (api.set_property_string)(mpv, cstr(k).as_ptr(), cstr(v).as_ptr()) };
                                    }
                                }
                                bridge_for_thread.send_event(events_channel, serde_json::to_value(meta).unwrap());
                                if let Some(qualities) = ytdl_qualities(api.get_property_string, api.free, mpv) {
                                    bridge_for_thread.send_event(events_channel, serde_json::to_value(qualities).unwrap());
                                }
                            }
                        }
                        MPV_EVENT_END_FILE => {
                            // mpv fires END_FILE for far more than "the stream
                            // died" — e.g. eof/stop/quit/redirect — and with
                            // keep-open=yes/idle=yes on a live HLS stream it's
                            // common to see a benign END_FILE immediately
                            // followed by a fresh FILE_LOADED as mpv internally
                            // re-opens the input. Treating every END_FILE as a
                            // dropped connection turned that normal transition
                            // into a reconnect storm (fresh streamlink
                            // resolution + reload every couple seconds).
                            // Only reason 4 (ERROR) is an actual failure.
                            let reason = if ev.data.is_null() {
                                None
                            } else {
                                Some(unsafe { (*(ev.data as *const MpvEventEndFile)).reason })
                            };
                            if reason == Some(MPV_END_FILE_REASON_ERROR) {
                                bridge_for_thread.send_event(
                                    events_channel,
                                    serde_json::to_value(MpvEventMsg::FileEnded { error: load_errors.take() }).unwrap(),
                                );
                            }
                        }
                        MPV_EVENT_PROPERTY_CHANGE => {
                            if ev.data.is_null() {
                                continue;
                            }
                            let prop = unsafe { &*(ev.data as *mut MpvEventProperty) };
                            if prop.data.is_null() {
                                // No duration: a live stream (or nothing loaded).
                                if unsafe { std::ffi::CStr::from_ptr(prop.name) }.to_bytes() == b"duration" {
                                    bridge_for_thread.send_event(
                                        events_channel,
                                        serde_json::to_value(MpvEventMsg::DurationChange { seconds: 0.0 }).unwrap(),
                                    );
                                }
                                continue;
                            }
                            let name = unsafe {
                                std::ffi::CStr::from_ptr(prop.name).to_string_lossy()
                            };
                            match (name.as_ref(), prop.format) {
                                ("time-pos", MPV_FORMAT_DOUBLE) => {
                                    let v = unsafe { *(prop.data as *const c_double) };
                                    if !position_throttle.should_send(v) {
                                        continue;
                                    }
                                    bridge_for_thread.send_event(
                                        events_channel,
                                        serde_json::to_value(MpvEventMsg::TimeUpdate { seconds: v })
                                            .unwrap(),
                                    );
                                }
                                ("duration", MPV_FORMAT_DOUBLE) => {
                                    let v = unsafe { *(prop.data as *const c_double) };
                                    bridge_for_thread.send_event(
                                        events_channel,
                                        serde_json::to_value(MpvEventMsg::DurationChange { seconds: v })
                                            .unwrap(),
                                    );
                                }
                                ("height", MPV_FORMAT_DOUBLE) => {
                                    let lines = unsafe { *(prop.data as *const c_double) } as u32;
                                    bridge_for_thread.send_event(
                                        events_channel,
                                        serde_json::to_value(MpvEventMsg::Height { lines }).unwrap(),
                                    );
                                }
                                ("hwdec-current", MPV_FORMAT_STRING) => {
                                    if let Some(hwdec) = unsafe { property_string(prop.data) } {
                                        bridge_for_thread.send_event(
                                            events_channel,
                                            serde_json::to_value(MpvEventMsg::Decoder { hwdec }).unwrap(),
                                        );
                                    }
                                }
                                ("eof-reached", MPV_FORMAT_FLAG) => {
                                    if unsafe { *(prop.data as *const c_int) } != 0 {
                                        bridge_for_thread.send_event(
                                            events_channel,
                                            serde_json::to_value(MpvEventMsg::Ended).unwrap(),
                                        );
                                    }
                                }
                                ("pause", MPV_FORMAT_FLAG) => {
                                    let v = unsafe { *(prop.data as *const c_int) };
                                    bridge_for_thread.send_event(
                                        events_channel,
                                        serde_json::to_value(MpvEventMsg::PauseChange { paused: v != 0 })
                                            .unwrap(),
                                    );
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }

                if file_opened {
                    let flags = unsafe { (api.render_context_update)(render_ctx) };

                    // Backpressure gate: don't render+send a new frame until
                    // the frontend acks the last one via frame_consumed().
                    // But WebView2's PostWebMessageAsJson (bridge.rs) has no
                    // delivery guarantee back to us, and a multi-MB
                    // base64-encoded frame payload has been observed to be
                    // silently dropped in transit on rare occasions — when
                    // that happens the ack this gate waits for never comes,
                    // wedging the tile on a permanently black canvas forever
                    // even though mpv keeps decoding fine underneath (the
                    // events channel, carrying much smaller payloads, is
                    // unaffected, so status still flips to "playing"). Treat
                    // a stale pending flag as a lost ack and force a fresh
                    // attempt rather than waiting indefinitely.
                    if frame_pending_for_thread.load(Ordering::Relaxed) {
                        if pending_since.is_some_and(|t: Instant| t.elapsed() > Duration::from_millis(750)) {
                            frame_pending_for_thread.store(false, Ordering::Relaxed);
                            pending_since = None;
                        }
                    } else {
                        pending_since = None;
                    }

                    if flags & MPV_RENDER_UPDATE_FRAME != 0
                        && !frame_pending_for_thread.load(Ordering::Relaxed)
                    {
                        let (w, h) = *size_for_thread.lock().unwrap();
                        let w = w.max(1);
                        let h = h.max(1);
                        let stride = w * 4;
                        let needed = (stride * h) as usize;
                        if pixel_buf.len() != needed {
                            pixel_buf = vec![0u8; needed];
                            cur_w = w;
                            cur_h = h;
                        }

                        let mut size_buf = [cur_w as i32, cur_h as i32];
                        let mut fmt_buf = *b"rgba\0";
                        let mut stride_buf: u64 = (cur_w * 4) as u64;

                        let mut render_params = [
                            MpvRenderParam {
                                param_type: MPV_RENDER_PARAM_SW_SIZE,
                                _pad: 0,
                                data: size_buf.as_mut_ptr() as *mut c_void,
                            },
                            MpvRenderParam {
                                param_type: MPV_RENDER_PARAM_SW_FORMAT,
                                _pad: 0,
                                data: fmt_buf.as_mut_ptr() as *mut c_void,
                            },
                            MpvRenderParam {
                                param_type: MPV_RENDER_PARAM_SW_STRIDE,
                                _pad: 0,
                                data: &mut stride_buf as *mut u64 as *mut c_void,
                            },
                            MpvRenderParam {
                                param_type: MPV_RENDER_PARAM_SW_POINTER,
                                _pad: 0,
                                data: pixel_buf.as_mut_ptr() as *mut c_void,
                            },
                            MpvRenderParam {
                                param_type: MPV_RENDER_PARAM_INVALID,
                                _pad: 0,
                                data: std::ptr::null_mut(),
                            },
                        ];

                        let rc = unsafe {
                            (api.render_context_render)(render_ctx, render_params.as_mut_ptr())
                        };
                        if rc == 0 {
                            unsafe { (api.render_context_report_swap)(render_ctx) };
                            frame_pending_for_thread.store(true, Ordering::Relaxed);
                            pending_since = Some(Instant::now());
                            let payload = encode_frame(cur_w, cur_h, &pixel_buf);
                            bridge_for_thread.send_event(frames_channel, payload);
                        }
                    }
                }

                thread::sleep(Duration::from_millis(8));
            }

            unsafe {
                (api.render_context_free)(render_ctx);
                (api.terminate_destroy)(mpv);
            }
        });

        init_rx
            .recv()
            .map_err(|e| format!("mpv worker thread died before init: {e}"))??;

        Ok(Self {
            handle,
            running,
            size,
            frame_pending,
            dll_path: dll_path_for_instance,
        })
    }

    fn with_handle<R>(&self, f: impl FnOnce(*mut c_void) -> R) -> Option<R> {
        let h = self.handle.lock().unwrap().0;
        if h.is_null() {
            None
        } else {
            Some(f(h))
        }
    }

    pub fn load_url(&self, url: &str) -> Result<(), String> {
        let api = get_libmpv(&self.dll_path)?;
        let escaped = url.replace('"', "\\\"");
        let cmd = format!("loadfile \"{escaped}\"");
        self.with_handle(|h| unsafe { (api.command_string)(h, cstr(&cmd).as_ptr()) });
        Ok(())
    }

    pub fn set_size(&self, w: u32, h: u32) {
        *self.size.lock().unwrap() = (w.max(1), h.max(1));
    }

    pub fn frame_consumed(&self) {
        self.frame_pending.store(false, Ordering::Relaxed);
    }

    pub fn set_property_string(&self, name: &str, value: &str) {
        if let Ok(api) = get_libmpv(&self.dll_path) {
            self.with_handle(|h| unsafe {
                (api.set_property_string)(h, cstr(name).as_ptr(), cstr(value).as_ptr())
            });
        }
    }

    /// Like set_property_string, but says whether mpv accepted the value.
    pub fn try_set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let api = get_libmpv(&self.dll_path)?;
        match self.with_handle(|h| unsafe { (api.set_property_string)(h, cstr(name).as_ptr(), cstr(value).as_ptr()) }) {
            Some(0) => Ok(()),
            Some(code) => Err(format!("mpv rejected {name}={value} (error {code})")),
            None => Err("player has shut down".into()),
        }
    }

    pub fn command(&self, args: &[String]) {
        if let Ok(api) = get_libmpv(&self.dll_path) {
            let cmd = args.join(" ");
            self.with_handle(|h| unsafe { (api.command_string)(h, cstr(&cmd).as_ptr()) });
        }
    }

    pub fn quit(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

impl Drop for MpvInstance {
    fn drop(&mut self) {
        self.quit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_events_are_limited_but_jumps_get_through() {
        let mut t = PositionThrottle::default();
        assert!(t.should_send(10.0));
        assert!(!t.should_send(10.04));
        assert!(t.should_send(40.0), "a skip forward");
        assert!(t.should_send(5.0), "a skip back");
        std::thread::sleep(std::time::Duration::from_millis(520));
        assert!(t.should_send(5.5));
    }
}
